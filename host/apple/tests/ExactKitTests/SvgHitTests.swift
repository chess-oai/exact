import CoreText
import XCTest
@testable import ExactCore
@testable import ExactKit
@testable import ExactEffects
@testable import ExactSvg
#if os(macOS)
import AppKit
#else
import UIKit
#endif

class SvgHitTests: XCTestCase {
    let identity = [1, 0, 0, 1, 0, 0]
    let red = [239, 68, 68, 255]

    func rect(_ x: Int = 10, _ y: Int = 5, _ w: Int = 100, _ h: Int = 50) -> [Int] {
        [0, x, y, 1, x + w, y, 1, x + w, y + h, 1, x, y + h, 3]
    }

    func shape(_ changes: [String: Any] = [:]) -> [String: Any] {
        ["id": 1, "n": 7, "h": 1, "o": 1, "p": rect(), "f": red,
         "w": 12, "ml": 4].merging(changes) { _, new in new }
    }

    private func gradient(radial: Bool = false) -> [String: Any] {
        var g: [String: Any] = ["t": identity, "st": [[0, red], [1, [255, 255, 0, 255]]]]
        if radial { g["rg"] = [0, 0, 0, 0, 0, 25] } else { g["lg"] = [10, 5, 110, 55] }
        return g
    }

    private func filtered(_ content: [String: Any], shadow: Bool = false, region: [Int] = [0, 0, 120, 60]) -> [String: Any] {
        let program = shadow
            ? region + [1, 6, -1, -3] + region + [0, 1, 1, 2, 2, 0, 0, 0, 1]
            : region + [1, 0, -1, -3] + region + [0, 1, 1]
        return ["id": 2, "n": 8, "g": 1, "o": 1, "c": [Any](),
                "fl": ["r": region, "k": 1, "p": program, "c": [content]]]
    }

    private func apply(_ elements: [[String: Any]], to svg: SvgScene) {
        svg.apply(["box": [0, 0, 120, 60], "t": identity, "els": elements], dark: false, clock: nil)
    }

    func testPaintServersMasksAndFiltersKeepTheShapesPress() {
        let host = CALayer(), svg = SvgScene()
        host.addSublayer(svg.root)
        let tile = shape(["p": rect(0, 0, 4, 4)])
        let pattern: [String: Any] = ["pt": [0, 0, 8, 8], "t": identity, "o": 1, "c": [tile]]
        let mask: [String: Any] = ["r": [0, 0, 120, 60], "k": 1, "t": identity, "l": 1,
                                   "c": [shape(["p": rect(0, 0, 120, 60), "f": [255, 255, 255, 255]])]]
        let circle = PreparedPath([0, 25, 0, 2, 25, 13.807, 13.807, 25, 0, 25,
                                   2, -13.807, 25, -25, 13.807, -25, 0,
                                   2, -25, -13.807, -13.807, -25, 0, -25,
                                   2, 13.807, -25, 25, -13.807, 25, 0, 3])
        let cases: [(String, [String: Any], CGPoint)] = [
            ("solid", shape(), CGPoint(x: 60, y: 30)),
            ("pattern", shape(["f": pattern]), CGPoint(x: 60, y: 30)),
            ("gradient", shape(["f": gradient()]), CGPoint(x: 60, y: 30)),
            ("disc", shape(["p": circle, "pos": [60, 30], "f": gradient(radial: true)]), CGPoint(x: 60, y: 30)),
            ("stroke", shape(["p": rect(20, 15, 80, 30), "f": NSNull(), "s": gradient()]), CGPoint(x: 20, y: 30)),
            ("masked", shape(["mk": mask]), CGPoint(x: 60, y: 30)),
            ("blurred", filtered(shape()), CGPoint(x: 60, y: 30)),
            ("clipped", shape(["cl": ["s": [[rect(30, 10, 60, 40), 0]]]]), CGPoint(x: 60, y: 30)),
            ("shadowed", filtered(shape(), shadow: true), CGPoint(x: 60, y: 30))
        ]
        for (name, element, point) in cases {
            apply([element], to: svg)
            XCTAssertEqual(svg.target(at: point), 7, name)
            XCTAssertNil(svg.target(at: CGPoint(x: 2, y: 2)), "\(name): outside the shape")
        }
        svg.reset()
    }

    func testServerPaintUsesTheFillRuleAndDashedStrokeOutline() {
        let host = CALayer(), svg = SvgScene()
        host.addSublayer(svg.root)
        let hole = shape(["p": rect() + rect(40, 20, 40, 20), "rule": 1, "f": gradient()])
        apply([hole], to: svg)
        XCTAssertEqual(svg.target(at: CGPoint(x: 20, y: 30)), 7)
        XCTAssertNil(svg.target(at: CGPoint(x: 60, y: 30)))

        let stroke = shape(["p": [0, 10, 30, 1, 110, 30], "f": NSNull(), "s": gradient(),
                            "w": 10, "dash": [10, 10], "cap": 0])
        apply([stroke], to: svg)
        XCTAssertEqual(svg.target(at: CGPoint(x: 15, y: 34)), 7)
        XCTAssertNil(svg.target(at: CGPoint(x: 25, y: 30)), "a dash gap")
        XCTAssertNil(svg.target(at: CGPoint(x: 15, y: 36)), "outside the stroke")
        XCTAssertNil(svg.target(at: CGPoint(x: 8, y: 30)), "a butt cap")
        svg.reset()
    }

    func testHitsFollowThePaintsTheSceneSaysTakeThem() {
        let host = CALayer(), svg = SvgScene()
        host.addSublayer(svg.root)
        // An empty gradient: the fill draws nothing but is set.
        apply([shape(["f": NSNull(), "hp": [1, 0]])], to: svg)
        XCTAssertEqual(svg.target(at: CGPoint(x: 60, y: 30)), 7, "a set fill that draws nothing")
        apply([shape(["hp": [0, 1]])], to: svg)
        XCTAssertNil(svg.target(at: CGPoint(x: 60, y: 30)), "visibleStroke: not the fill")
        XCTAssertEqual(svg.target(at: CGPoint(x: 12, y: 30)), 7, "visibleStroke: the stroke, unpainted")
        apply([shape(["hp": [0, 0]])], to: svg)
        XCTAssertNil(svg.target(at: CGPoint(x: 60, y: 30)), "hidden")
        svg.reset()
    }

    func testMasksIgnoreCoverageButKeepIntersectingClips() {
        let host = CALayer(), svg = SvgScene()
        host.addSublayer(svg.root)
        let mask: [String: Any] = ["r": [0, 0, 1, 1], "k": 1, "t": identity, "l": 1, "c": [Any]()]
        let clip: [String: Any] = ["s": [[rect(30, 0, 60, 60), 0]],
                                   "n": ["s": [[rect(0, 20, 120, 20), 0]]]]
        apply([shape(["mk": mask, "cl": clip, "o": 0])], to: svg)
        XCTAssertEqual(svg.target(at: CGPoint(x: 60, y: 30)), 7, "neither mask coverage nor opacity limits hits")
        XCTAssertNil(svg.target(at: CGPoint(x: 20, y: 30)))
        XCTAssertNil(svg.target(at: CGPoint(x: 60, y: 10)))
        svg.reset()
    }

    func testFiltersKeepDescendantTargetsAndIgnoreTheirPaintRegion() {
        let host = CALayer(), svg = SvgScene()
        host.addSublayer(svg.root)
        let back = shape(["id": 3, "n": 9])
        let front = shape(["f": gradient(), "p": rect(0, 0, 20, 20)])
        let group: [String: Any] = ["id": 4, "n": 10, "h": 1, "g": 1, "o": 0,
                                    "tf": ["o": [0, 0], "i": identity, "m": [1, 0, 0, 1, 40, 20]], "c": [front]]
        for shadow in [false, true] {
            apply([back, filtered(group, shadow: shadow, region: [0, 0, 5, 5])], to: svg)
            XCTAssertEqual(svg.target(at: CGPoint(x: 50, y: 30)), 7, "the child takes its press outside the filter region")
            XCTAssertEqual(svg.target(at: CGPoint(x: 20, y: 30)), 9, "outside the filtered geometry")
            var bubbling = group
            var child = front
            child.removeValue(forKey: "h")
            bubbling["c"] = [child]
            apply([back, filtered(bubbling, shadow: shadow)], to: svg)
            XCTAssertEqual(svg.target(at: CGPoint(x: 50, y: 30)), 10, "the press reaches its nearest handler")
            child["pn"] = 1
            bubbling["c"] = [child]
            apply([back, filtered(bubbling, shadow: shadow)], to: svg)
            XCTAssertEqual(svg.target(at: CGPoint(x: 50, y: 30)), 9, "pointer-events none passes through")
        }
        apply([back], to: svg)
        XCTAssertEqual(svg.target(at: CGPoint(x: 50, y: 30)), 9, "removed filter content takes no press")
        svg.reset()
        XCTAssertNil(svg.target(at: CGPoint(x: 50, y: 30)))
    }

    func testNestedFiltersKeepClipsAndRemovingAFilterRestoresServerPaint() throws {
        let host = CALayer(), svg = SvgScene()
        host.addSublayer(svg.root)
        let front = shape(["f": gradient()])
        var inner = filtered(front)
        inner["id"] = 5
        inner["cl"] = ["s": [[rect(30, 10, 60, 40), 0]]]
        inner["mk"] = ["r": [0, 0, 1, 1], "k": 1, "t": identity, "c": [Any]()]
        apply([filtered(inner)], to: svg)
        XCTAssertEqual(svg.target(at: CGPoint(x: 60, y: 30)), 7)
        XCTAssertNil(svg.target(at: CGPoint(x: 20, y: 30)))

        apply([front], to: svg)
        XCTAssertEqual(svg.target(at: CGPoint(x: 20, y: 30)), 7)
        let ctx = try XCTUnwrap(CGContext(data: nil, width: 120, height: 60, bitsPerComponent: 8,
                                          bytesPerRow: 480, space: CGColorSpaceCreateDeviceRGB(),
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        svg.root.render(in: ctx)
        let bytes = try XCTUnwrap(ctx.data).assumingMemoryBound(to: UInt8.self)
        XCTAssertEqual(bytes[30 * 480 + 60 * 4 + 3], 255, "the unfiltered gradient paints again")
        svg.reset()
    }

    func testNonScalingBoundingBoxUsesLocalObjectBounds() {
        let host = CALayer(), svg = SvgScene()
        host.addSublayer(svg.root)
        // 40×40 square [30..70, 30..70] rotated 45° about (50, 50) with non-scaling-stroke:
        // baked diamond path vertices are (50, 21.7157), (78.2843, 50), (50, 78.2843), (21.7157, 50).
        let c = cos(-Double.pi / 4), s = sin(-Double.pi / 4)
        let tx = 50.0 - 50.0 * c + 50.0 * s
        let ty = 50.0 - 50.0 * s - 50.0 * c
        let diamond: [Double] = [0, 50, 21.7157, 1, 78.2843, 50, 1, 50, 78.2843, 1, 21.7157, 50, 3]
        let under = shape(["id": 100, "n": 100, "hv": 1, "p": rect(0, 0, 100, 100), "cu": "grab"])
        let rotated = shape([
            "id": 101, "n": 101, "hv": 1, "p": diamond, "inv": identity,
            "hp": [0, 0, 1], "bb": [30.0, 30.0, 40.0, 40.0, c, s, -s, c, tx, ty], "cu": "pointer",
        ])
        let emptyBb = shape(["id": 102, "n": 102, "hv": 1, "p": rect(0, 0, 100, 100), "hp": [0, 0, 1], "bb": [] as [Double]])
        svg.apply(["box": [0, 0, 100, 100], "t": identity, "els": [under, rotated, emptyBb]], dark: false, clock: nil)
        // (25, 25) is inside the rotated diamond's post-rotation AABB [21.72..78.28] but outside local [30..70].
        let miss = svg.pointerHit(at: CGPoint(x: 25, y: 25))
        XCTAssertEqual(miss.hover, [100], "(25,25) must miss rotated non-scaling bounding-box and hit underlying element")
        XCTAssertEqual(miss.cursor, "grab")
        let inside = svg.pointerHit(at: CGPoint(x: 50, y: 25))
        XCTAssertEqual(inside.hover, [101], "(50,25) lies inside the rotated square's local bounds")
        XCTAssertEqual(inside.cursor, "pointer")
        // Clipped scene rejects out-of-box hits; unclipped scene allows them.
        let overflowRect = shape(["id": 103, "n": 103, "hv": 1, "p": rect(90, 10, 30, 80)])
        svg.apply(["box": [0, 0, 100, 100], "clip": 1, "t": identity, "els": [overflowRect]], dark: false, clock: nil)
        XCTAssertTrue(svg.hits(at: CGPoint(x: 95, y: 50)))
        XCTAssertFalse(svg.hits(at: CGPoint(x: 110, y: 50)), "clipped scene must reject out-of-box hits")
        svg.apply(["box": [0, 0, 100, 100], "t": identity, "els": [overflowRect]], dark: false, clock: nil)
        XCTAssertTrue(svg.hits(at: CGPoint(x: 110, y: 50)), "unclipped scene hits out-of-box painted shape")
        svg.reset()
    }

    func testPointerHitHoverPathCursorsUseTextFilterAndSimpleBinary() throws {
        let host = CALayer(), svg = SvgScene()
        host.addSublayer(svg.root)
        let triA: [Int] = [0, 10, 10, 1, 90, 10, 1, 90, 90, 3]
        let triB: [Int] = [0, 10, 10, 1, 10, 90, 1, 90, 90, 3]
        let a = shape(["id": 11, "n": 11, "hv": 1, "p": triA, "cu": "crosshair"])
        let b = shape(["id": 12, "n": 12, "h": 1, "hv": 1, "p": triB, "cu": "pointer"])
        let c = shape(["id": 13, "n": 13, "p": rect(100, 10, 20, 20)]) // auto cursor
        let g: [String: Any] = ["id": 10, "n": 10, "hv": 1, "g": 1, "o": 1, "c": [a, b, c]]
        let cover = shape(["id": 14, "n": 14, "hv": 1, "pn": 1, "p": rect(50, 10, 40, 40), "cu": "grab"])
        // `<use>` shadow child has no `h`/`hv` (suppressed by Rust) and keeps its resolved CSS cursor.
        let shadow = shape(["id": 21, "n": 99, "p": rect(130, 10, 30, 30), "cu": "grab"]).filter { $0.key != "h" }
        let useEl: [String: Any] = ["id": 20, "n": 20, "h": 1, "hv": 1, "g": 1, "o": 1, "c": [shadow]]
        let textEl: [String: Any] = [
            "id": 30, "n": 30, "hv": 1, "o": 1,
            "tx": [["x": 10, "y": 140, "an": 0, "bl": 0, "runs": [
                ["t": "MM", "dx": 0, "dy": 0, "fs": 28, "fw": 700, "ff": 0, "it": 0, "ls": 0,
                 "f": red, "s": NSNull(), "w": 0, "cap": 0, "join": 0, "ml": 4, "cu": "cell"],
                ["t": "XX", "dx": 10, "dy": 0, "fs": 28, "fw": 700, "ff": 0, "it": 0, "ls": 0,
                 "f": red, "s": NSNull(), "w": 0, "cap": 0, "join": 0, "ml": 4, "pn": 1, "cu": "wait"],
            ]]],
        ]
        svg.apply(["box": [0, 0, 200, 160], "t": identity, "els": [g, cover, useEl, textEl]], dark: false, clock: nil)
        XCTAssertTrue(svg.hasHover)
        XCTAssertTrue(svg.containsHover(11))
        XCTAssertTrue(svg.containsHover(20))
        XCTAssertFalse(svg.containsHover(99))
        XCTAssertTrue(svg.hasShapeCursor(rootCursor: "auto"))
        XCTAssertTrue(svg.hasShapeCursor(rootCursor: "crosshair"))

        let hitA = svg.pointerHit(at: CGPoint(x: 70, y: 30))
        XCTAssertEqual(hitA.hover, [11, 10], "pointer-events:none cover passes through to a under g")
        XCTAssertEqual(hitA.cursor, "crosshair")

        let hitB = svg.pointerHit(at: CGPoint(x: 30, y: 70))
        XCTAssertEqual(hitB.hover, [12, 10])
        XCTAssertEqual(hitB.cursor, "pointer")

        let hitAuto = svg.pointerHit(at: CGPoint(x: 110, y: 20))
        XCTAssertEqual(hitAuto.hover, [10])
        XCTAssertEqual(hitAuto.cursor, "auto")

        let hitUse = svg.pointerHit(at: CGPoint(x: 145, y: 25))
        XCTAssertEqual(hitUse.hover, [20], "<use> retargets hover to the use element")
        XCTAssertEqual(hitUse.cursor, "grab", "<use> keeps CSS cursor inheritance")
        XCTAssertEqual(svg.target(at: CGPoint(x: 145, y: 25)), 20)

        let hitBlank = svg.pointerHit(at: CGPoint(x: 5, y: 5))
        XCTAssertTrue(hitBlank.hover.isEmpty)
        XCTAssertNil(hitBlank.cursor)
        XCTAssertFalse(svg.hits(at: CGPoint(x: 5, y: 5)))
        XCTAssertTrue(svg.hits(at: CGPoint(x: 70, y: 30)))

        // Text run `"MM"` hovers `<text>` with `"cell"`; `"XX"` with `pn: 1` passes through.
        var hitText = false
        for x in stride(from: 10.0, through: 80.0, by: 2.0) {
            for y in stride(from: 112.0, through: 142.0, by: 2.0) {
                let h = svg.pointerHit(at: CGPoint(x: x, y: y))
                if h.cursor == "cell" {
                    XCTAssertEqual(h.hover, [30])
                    hitText = true
                }
                XCTAssertNotEqual(h.cursor, "wait", "pointer-events:none tspan must not hit")
            }
        }
        XCTAssertTrue(hitText, "visible text run must hit with its computed cursor")
        apply([cover], to: svg)
        XCTAssertFalse(svg.hasShapeCursor(rootCursor: "auto"), "pointer-events:none shape must not trigger shape cursor tracking")

        // Filtered hoverable shape deduplicates synthetic group/inner pair.
        let filtShape = shape(["id": 41, "n": 40, "hv": 1, "p": rect(10, 10, 40, 40), "cu": "move"])
        var filt = filtered(filtShape)
        filt["id"] = 40; filt["n"] = 40; filt["hv"] = 1
        apply([filt], to: svg)
        let hitFilt = svg.pointerHit(at: CGPoint(x: 25, y: 25))
        XCTAssertEqual(hitFilt.hover, [40], "filtered element must not duplicate its node id")
        XCTAssertEqual(hitFilt.cursor, "move")

        // SimpleSvgScene binary path carries hoverable flag and auto cursor.
        let simpleShape = SimpleSvgShape(
            uid: 50, node: 50, digest: 1, opacity: 1, position: .zero,
            fill: .fixed(255, 0, 0, 255), stroke: .none, lineWidth: 0, lineCap: 0,
            lineJoin: 0, miterLimit: 4, evenOdd: false, passes: false, pressable: false,
            hoverable: true, hitFill: true, hitStroke: false, hitBounds: false, segOffset: 0, segCount: 4
        )
        var segs = Data()
        func appendF32(_ v: Float) { var le = v.bitPattern.littleEndian; segs.append(Data(bytes: &le, count: 4)) }
        segs.append(0); appendF32(10); appendF32(10)
        segs.append(1); appendF32(50); appendF32(10)
        segs.append(1); appendF32(50); appendF32(50)
        segs.append(3)
        let simple = SimpleSvgScene(box: CGRect(x: 0, y: 0, width: 100, height: 100), clip: false,
                                    view: .identity, shapes: [simpleShape], payload: segs)
        svg.applySimple(simple, dark: false)
        XCTAssertTrue(svg.hasHover)
        XCTAssertFalse(svg.hasShapeCursor(rootCursor: "auto"))
        XCTAssertTrue(svg.hasShapeCursor(rootCursor: "crosshair"))
        let hitSimple = svg.pointerHit(at: CGPoint(x: 30, y: 30))
        XCTAssertEqual(hitSimple.hover, [50])
        XCTAssertEqual(hitSimple.cursor, "auto")

        // SVG `<text>` hits across character cells (including spaces and glyph interiors) and honours `pointer-events="all"`
        // even when `fill`/`stroke` are absent (`visibility="hidden"` or `fill="none"`).
        let underSlice = shape(["id": 60, "n": 60, "hv": 1, "p": rect(0, 0, 120, 60), "f": red, "cu": "crosshair"])
        let labelRun: [String: Any] = [
            "t": "O O", "dx": 0.0, "dy": 0.0, "fs": 24.0, "fw": 400, "ff": 0, "it": 0, "ls": 0.0,
            "f": [0, 0, 0, 255], "s": NSNull(), "w": 0.0, "cap": 0, "join": 0, "ml": 4.0, "cu": "pointer",
        ]
        let labelEl: [String: Any] = [
            "id": 61, "n": 61, "hv": 1, "o": 1.0,
            "tx": [["x": 10.0, "y": 40.0, "an": 0, "bl": 0, "runs": [labelRun]]],
        ]
        let hiddenAllRun: [String: Any] = [
            "t": "O O", "dx": 0.0, "dy": 0.0, "fs": 24.0, "fw": 400, "ff": 0, "it": 0, "ls": 0.0,
            "f": NSNull(), "s": NSNull(), "w": 0.0, "cap": 0, "join": 0, "ml": 4.0, "cu": "grab",
        ]
        let hiddenAllEl: [String: Any] = [
            "id": 62, "n": 62, "hv": 1, "o": 1.0,
            "tx": [["x": 10.0, "y": 80.0, "an": 0, "bl": 0, "runs": [hiddenAllRun]]],
        ]
        let noneRun: [String: Any] = [
            "t": "O O", "dx": 0.0, "dy": 0.0, "fs": 24.0, "fw": 400, "ff": 0, "it": 0, "ls": 0.0,
            "f": [0, 0, 0, 255], "s": NSNull(), "w": 0.0, "cap": 0, "join": 0, "ml": 4.0, "pn": 1, "cu": "help",
        ]
        let noneEl: [String: Any] = [
            "id": 63, "n": 63, "hv": 1, "o": 1.0,
            "tx": [["x": 60.0, "y": 40.0, "an": 0, "bl": 0, "runs": [noneRun]]],
        ]
        apply([underSlice, labelEl, hiddenAllEl, noneEl], to: svg)
        let font = SvgScene.systemFonts(24.0, 400, 0, false)
        let lineOO = CTLineCreateWithAttributedString(NSAttributedString(string: "O O", attributes: [.init(kCTFontAttributeName as String): font]))
        let lineWidth = CGFloat(CTLineGetTypographicBounds(lineOO, nil, nil, nil))
        let spaceMid = CGPoint(x: 10.0 + lineWidth * 0.5, y: 32.0)
        let firstOCenter = CGPoint(x: 10.0 + lineWidth * 0.2, y: 32.0)
        let hitSpace = svg.pointerHit(at: spaceMid)
        XCTAssertEqual(hitSpace.hover, [61], "space in 'O O' must hit the label, not the underlying slice")
        XCTAssertEqual(hitSpace.cursor, "pointer")
        let hitInterior = svg.pointerHit(at: firstOCenter)
        XCTAssertEqual(hitInterior.hover, [61], "interior of 'O' must hit the label's character cell")
        XCTAssertEqual(hitInterior.cursor, "pointer")
        let hitHiddenAll = svg.pointerHit(at: CGPoint(x: 10.0 + lineWidth * 0.5, y: 72.0))
        XCTAssertEqual(hitHiddenAll.hover, [62], "hidden/unfilled text with pointer-events=all must still hit its character cell")
        XCTAssertEqual(hitHiddenAll.cursor, "grab")
        let hitNoneText = svg.pointerHit(at: CGPoint(x: 60.0 + lineWidth * 0.5, y: 32.0))
        XCTAssertEqual(hitNoneText.hover, [60], "pointer-events=none text must fall through to underlying slice")
        XCTAssertEqual(hitNoneText.cursor, "crosshair")

        // `pointer-events="bounding-box"` hits the tight path bounding box in both JSON and `OP_SVG_SIMPLE` encodings.
        let tri: [Double] = [0, 80, 60, 1, 120, 60, 1, 120, 100, 3]
        let bg = shape(["id": 70, "n": 70, "hv": 1, "p": rect(0, 0, 160, 120), "f": red, "cu": "default"])
        let triJson = shape(["id": 71, "n": 71, "hv": 1, "p": tri, "f": [37, 99, 235, 255], "hp": [0, 0, 1], "cu": "pointer"])
        apply([bg, triJson], to: svg)
        let hitBbJson = svg.pointerHit(at: CGPoint(x: 82, y: 95))
        XCTAssertEqual(hitBbJson.hover, [71], "(82,95) lies inside triangle's bounding box in JSON scene")
        XCTAssertEqual(hitBbJson.cursor, "pointer")
        XCTAssertEqual(svg.pointerHit(at: CGPoint(x: 75, y: 95)).hover, [70], "(75,95) lies outside triangle's bounding box")

        var bbPayload = Data()
        func putU32(_ v: UInt32) { var le = v.littleEndian; withUnsafeBytes(of: &le) { bbPayload.append(contentsOf: $0) } }
        func putU64(_ v: UInt64) { var le = v.littleEndian; withUnsafeBytes(of: &le) { bbPayload.append(contentsOf: $0) } }
        func putF32(_ v: Float) { putU32(v.bitPattern) }
        bbPayload.append(0x02) // has_view
        putF32(0); putF32(0); putF32(160); putF32(120)
        putF32(1); putF32(0); putF32(0); putF32(1); putF32(0); putF32(0)
        bbPayload.append(1) // 1 shape
        bbPayload.append(72); putU32(72); putU64(0xABCD)
        bbPayload.append((1 << 2) | (1 << 3) | (1 << 4) | (1 << 7)) // bounding-box + hoverable
        putF32(1.0)
        bbPayload.append(1); bbPayload.append(contentsOf: [37, 99, 235, 255]) // fill
        bbPayload.append(4) // M(80,60) L(120,60) L(120,100) Z
        bbPayload.append(0); putF32(80); putF32(60)
        bbPayload.append(1); putF32(120); putF32(60)
        bbPayload.append(1); putF32(120); putF32(100)
        bbPayload.append(3)
        let bbSimple = try bbPayload.withUnsafeBytes { raw -> SimpleSvgScene in
            var reader = BinaryBatchReader(bytes: raw.bindMemory(to: UInt8.self))
            return try reader.readSimpleSvgScene(payload: bbPayload)
        }
        XCTAssertTrue(bbSimple.shapes[0].hitBounds)
        XCTAssertFalse(bbSimple.shapes[0].passes)
        svg.applySimple(bbSimple, dark: false)
        XCTAssertEqual(svg.pointerHit(at: CGPoint(x: 82, y: 95)).hover, [72], "(82,95) hits bounding-box shape in OP_SVG_SIMPLE")
        XCTAssertTrue(svg.pointerHit(at: CGPoint(x: 75, y: 95)).hover.isEmpty)
        svg.reset()
    }

    #if os(macOS)
    final class KeyWindow: NSWindow {
        var key = true
        var invalidatedCursorRectViews: [NSView] = []
        override var isKeyWindow: Bool { key }
        override func invalidateCursorRects(for aView: NSView) {
            invalidatedCursorRectViews.append(aView)
            super.invalidateCursorRects(for: aView)
        }
    }

    func testMacPresenterSvgShapeHoverCursorAndFollowPointer() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "svg-hover-mac")
        defer { session.destroy(); NSCursor.arrow.set() }
        let p = session.presenter
        p.viewport.frame = NSRect(x: 0, y: 0, width: 320, height: 220)
        let window = KeyWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        defer { window.close() }

        let triA: [Int] = [0, 10, 10, 1, 90, 10, 1, 90, 90, 3]
        let triB: [Int] = [0, 10, 10, 1, 10, 90, 1, 90, 90, 3]
        func makeScene(includeB: Bool = true) -> [String: Any] {
            var gChildren: [[String: Any]] = [
                shape(["id": 11, "n": 11, "hv": 1, "p": triA, "cu": "crosshair"]),
            ]
            if includeB {
                gChildren.append(shape(["id": 12, "n": 12, "hv": 1, "p": triB, "cu": "pointer"]))
            }
            let g: [String: Any] = ["id": 10, "n": 10, "hv": 1, "g": 1, "o": 1, "c": gChildren]
            let autoBox = shape(["id": 13, "n": 13, "p": rect(100, 10, 30, 30)]).filter { $0.key != "h" }
            let shadow = shape(["id": 21, "n": 99, "p": rect(140, 10, 30, 30), "cu": "grab"]).filter { $0.key != "h" }
            let useEl: [String: Any] = ["id": 20, "n": 20, "hv": 1, "g": 1, "o": 1, "c": [shadow]]
            return ["box": [0, 0, 200, 100], "t": identity, "els": [g, autoBox, useEl]]
        }

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "svg", "handlers": ["hover"], "style": ["cursor": "crosshair"]],
            ["op": "svg", "id": 2, "scene": makeScene()],
            ["op": "create", "id": 3, "kind": "view", "style": ["cursor": "grab"]],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3, 4]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 220],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 200, "h": 100],
            ["op": "frame", "id": 3, "x": 0, "y": 110, "w": 200, "h": 40],
            ["op": "frame", "id": 4, "x": 0, "y": 160, "w": 200, "h": 40],
        ]))
        p.viewport.layoutSubtreeIfNeeded()
        let svgView = try XCTUnwrap(p.views[2])
        let grabBox = try XCTUnwrap(p.views[3])
        let plainBox = try XCTUnwrap(p.views[4])
        XCTAssertTrue(svgView.hasSvgShapeCursor)

        var log: [String] = []
        let names: [UInt32: String] = [2: "s", 3: "other", 10: "g", 11: "a", 12: "b", 20: "u"]
        p.onHover = { id, over in log.append("\(names[id] ?? "#\(id)")\(over ? "+" : "-")") }

        func move(to view: NSView, _ local: NSPoint) {
            let pt = view.convert(local, to: nil)
            let ev = NSEvent.mouseEvent(with: .mouseMoved, location: pt, modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, eventNumber: 0, clickCount: 0, pressure: 0)!
            p.trackPointer(ev)
        }

        // Enter a under g under s -> crosshair cursor.
        move(to: svgView, NSPoint(x: 70, y: 30))
        XCTAssertEqual(log, ["s+", "g+", "a+"])
        XCTAssertTrue(NSCursor.current === NSCursor.crosshair)

        // Move to b -> leaves a, enters b; cursor becomes pointingHand.
        move(to: svgView, NSPoint(x: 30, y: 70))
        XCTAssertEqual(log, ["s+", "g+", "a+", "a-", "b+"])
        XCTAssertTrue(NSCursor.current === NSCursor.pointingHand)

        // Move to auto-cursor shape -> leaves b and g, s stays hovered; cursor resets to arrow.
        move(to: svgView, NSPoint(x: 115, y: 25))
        XCTAssertEqual(log, ["s+", "g+", "a+", "a-", "b+", "b-", "g-"])
        XCTAssertTrue(NSCursor.current === NSCursor.arrow)

        // Move to blank space inside svg -> cursor returns to svg's crosshair.
        move(to: svgView, NSPoint(x: 5, y: 5))
        XCTAssertTrue(NSCursor.current === NSCursor.crosshair)

        // Move onto `<use>` -> enters u, cursor becomes openHand (`grab`).
        move(to: svgView, NSPoint(x: 155, y: 25))
        XCTAssertEqual(log, ["s+", "g+", "a+", "a-", "b+", "b-", "g-", "u+"])
        XCTAssertTrue(NSCursor.current === NSCursor.openHand)

        // Leave svg onto plain box -> leaves u then s; cursor returns to arrow.
        move(to: plainBox, NSPoint(x: 20, y: 20))
        XCTAssertEqual(log, ["s+", "g+", "a+", "a-", "b+", "b-", "g-", "u+", "u-", "s-"])
        XCTAssertTrue(NSCursor.current === NSCursor.arrow)

        // `cursorUpdate` on svg sets the shape cursor directly.
        let updatePt = svgView.convert(NSPoint(x: 30, y: 70), to: nil)
        let updateEv = NSEvent.enterExitEvent(with: .cursorUpdate, location: updatePt, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, trackingNumber: 0, userData: nil)!
        svgView.cursorUpdate(with: updateEv)
        XCTAssertTrue(NSCursor.current === NSCursor.pointingHand)

        // Moving onto grab box restores grab cursor; non-key window leaves NSCursor untouched.
        move(to: grabBox, NSPoint(x: 20, y: 20))
        XCTAssertTrue(NSCursor.current === NSCursor.openHand)
        window.key = false
        NSCursor.resizeUpDown.set()
        move(to: svgView, NSPoint(x: 30, y: 70))
        XCTAssertEqual(p.svgCursorName, "pointer")
        XCTAssertTrue(NSCursor.current === NSCursor.resizeUpDown, "non-key window must not change system cursor")
        window.key = true

        // `.svg` op removing hovered shape `b` triggers followPointer -> hoverUnderPointer leaves `b`.
        log.removeAll()
        let agent = Agent(session: session)
        let reply = agent.tap(["id": 2, "hover": true, "at": [30.0, 70.0]])
        XCTAssertNil(reply["error"], "\(reply)")
        XCTAssertEqual(p.hoveredSvg, [12, 10])
        log.removeAll()
        p.apply(wireBatch([["op": "svg", "id": 2, "scene": makeScene(includeB: false)]]))
        XCTAssertTrue(p.followPending, ".svg op must schedule followPointer")
        p.hoverUnderPointer()
        XCTAssertEqual(log, ["b-", "g-"])
        XCTAssertTrue(p.hoveredSvg.isEmpty)

        // `pointer-events: none` on `<svg>` passes through outside shapes and hits inner shapes.
        p.apply(wireBatch([
            ["op": "style", "id": 2, "style": ["pointer_events": "none"]],
            ["op": "svg", "id": 2, "scene": makeScene(includeB: true)],
        ]))
        let content = try XCTUnwrap(window.contentView)
        func hitAt(_ local: NSPoint) -> NSView? {
            let pt = svgView.convert(local, to: nil)
            return content.hitTest(content.superview?.convert(pt, from: nil) ?? pt)
        }
        let missHit = hitAt(NSPoint(x: 5, y: 5))
        XCTAssertTrue(missHit === p.views[1], "blank svg under pointer-events:none passes through")
        let shapeHit = hitAt(NSPoint(x: 30, y: 70))
        XCTAssertTrue(shapeHit === svgView, "hit shape inside pointer-events:none svg still hits")

        // Reentrant onHover superseding setHoverPath must not double-leave.
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["pointer_events": "auto"]]]))
        log.removeAll()
        p.agentPointer = nil
        move(to: svgView, NSPoint(x: 30, y: 70))
        log.removeAll()
        var reentered = false
        p.onHover = { id, over in
            log.append("\(names[id] ?? "#\(id)")\(over ? "+" : "-")")
            if id == 12, !over, !reentered {
                reentered = true
                p.setHoverPath([])
            }
        }
        move(to: plainBox, NSPoint(x: 20, y: 20))
        XCTAssertEqual(log, ["b-", "g-", "s-"], "reentrant clear must not double-leave b")
        XCTAssertTrue(p.hoveredSvg.isEmpty)
    }

    func testMacSheetHoverCursorUpdateOcclusionAndRowRenew() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "svg-mac-edge")
        defer { session.destroy() }
        let p = session.presenter
        p.dialogs.painted = false
        let window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 240),
                               styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        defer { p.dialogs.reset(); window.close(); NSCursor.arrow.set() }

        let triA: [Int] = [0, 10, 10, 1, 90, 10, 1, 90, 90, 3]
        let triB: [Int] = [0, 10, 10, 1, 10, 90, 1, 90, 90, 3]
        let leftRect = rect(10, 10, 80, 80)
        let sheetScene: [String: Any] = ["box": [0, 0, 200, 100], "t": identity, "els": [
            ["id": 10, "n": 10, "hv": 1, "g": 1, "o": 1, "c": [
                shape(["id": 11, "n": 11, "hv": 1, "p": triA, "cu": "crosshair"]),
                shape(["id": 12, "n": 12, "hv": 1, "p": triB, "cu": "pointer"]),
            ]],
        ]]
        let occlusionScene: [String: Any] = ["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 31, "n": 31, "p": leftRect, "cu": "pointer", "pe": "auto"]),
        ]]
        let renewGrabScene: [String: Any] = ["box": [0, 0, 100, 40], "t": identity, "els": [
            shape(["id": 41, "n": 41, "p": rect(0, 0, 100, 40), "cu": "grab"]),
        ]]
        let renewInheritedScene: [String: Any] = ["box": [0, 0, 100, 40], "t": identity, "els": [
            shape(["id": 41, "n": 41, "p": rect(0, 0, 100, 40), "cu": "pointer"]),
        ]]

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["cursor": "grab"]],
            ["op": "create", "id": 3, "kind": "svg", "style": ["pointer_events": "none"]],
            ["op": "svg", "id": 3, "scene": occlusionScene],
            ["op": "create", "id": 4, "kind": "view", "style": ["cursor": "text"]],
            ["op": "create", "id": 5, "kind": "svg", "style": ["cursor": "pointer"]],
            ["op": "svg", "id": 5, "scene": renewGrabScene],
            ["op": "create", "id": 6, "kind": "button", "props": ["commandfor": "chart-sheet", "command": "show-modal"]],
            ["op": "create", "id": 7, "kind": "view", "props": ["semanticTag": "dialog", "id": "chart-sheet", "closedby": "any"]],
            ["op": "create", "id": 8, "kind": "svg", "handlers": ["hover"]],
            ["op": "svg", "id": 8, "scene": sheetScene],
            ["op": "children", "id": 7, "ids": [8]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6, 7]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 240],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 200, "h": 100],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 200, "h": 100],
            ["op": "frame", "id": 4, "x": 10, "y": 10, "w": 40, "h": 40],
            ["op": "frame", "id": 5, "x": 0, "y": 120, "w": 100, "h": 40],
            ["op": "frame", "id": 6, "x": 0, "y": 170, "w": 60, "h": 30],
            ["op": "frame", "id": 7, "x": 0, "y": 0, "w": 220, "h": 120],
            ["op": "frame", "id": 8, "x": 10, "y": 10, "w": 200, "h": 100],
        ]))
        p.viewport.layoutSubtreeIfNeeded()

        // 1. `cursorUpdate` ignores points covered by an occluding sibling overlay or falling through `pointer-events: none`.
        let occSvg = try XCTUnwrap(p.views[3])
        func cursorUpdate(_ view: NodeView, at local: NSPoint) {
            let pt = view.convert(local, to: nil)
            let ev = NSEvent.enterExitEvent(with: .cursorUpdate, location: pt, modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, eventNumber: 0, trackingNumber: 0, userData: nil)!
            view.cursorUpdate(with: ev)
        }
        NSCursor.iBeam.set()
        cursorUpdate(occSvg, at: NSPoint(x: 25, y: 25)) // covered by sibling overlay id=4
        XCTAssertTrue(NSCursor.current === NSCursor.iBeam, "occluding sibling overlay must keep its cursor")
        NSCursor.openHand.set()
        cursorUpdate(occSvg, at: NSPoint(x: 150, y: 50)) // blank half of pointer-events:none svg over grab box id=2
        XCTAssertTrue(NSCursor.current === NSCursor.openHand, "blank pointer-events:none svg must not overwrite underlying cursor")
        cursorUpdate(occSvg, at: NSPoint(x: 70, y: 70)) // uncovered leftRect shape with pointer-events:auto
        XCTAssertTrue(NSCursor.current === NSCursor.pointingHand, "uncovered hit shape sets its cursor")

        // 2. Virtualized row `renew` invalidates cursor rects when shape cursor overrides disappear.
        let renewSvg = try XCTUnwrap(p.views[5])
        XCTAssertTrue(renewSvg.hasSvgShapeCursor)
        XCTAssertTrue(renewSvg.trackingAreas.contains { $0.options.contains(.cursorUpdate) })
        window.invalidatedCursorRectViews.removeAll()
        p.apply(wireBatch([
            ["op": "renew", "id": 5],
            ["op": "svg", "id": 5, "scene": renewInheritedScene],
        ]))
        XCTAssertFalse(renewSvg.hasSvgShapeCursor)
        XCTAssertFalse(renewSvg.trackingAreas.contains { $0.options.contains(.cursorUpdate) })
        XCTAssertTrue(window.invalidatedCursorRectViews.contains { $0 === renewSvg },
                      "renewing an svg whose shape cursor overrides disappeared must invalidate cursor rects")
        XCTAssertTrue(renewSvg.boxCursor === NSCursor.pointingHand)

        // 3. Separate-window sheet dispatches SVG shape hover transitions and clears on exit.
        p.press(6)
        let sheetSvg = try XCTUnwrap(p.views[8])
        let sheetWindow = try XCTUnwrap(sheetSvg.window)
        XCTAssertTrue(sheetWindow !== window && p.hosts(sheetWindow), "dialog opens in a separate sheet window")
        var log: [String] = []
        let names: [UInt32: String] = [8: "s", 10: "g", 11: "a", 12: "b"]
        p.onHover = { id, over in log.append("\(names[id] ?? "#\(id)")\(over ? "+" : "-")") }

        func sheetEvent(_ type: NSEvent.EventType, _ point: NSPoint) {
            let ev: NSEvent = type == .mouseExited
                ? NSEvent.enterExitEvent(with: .mouseExited, location: point, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: sheetWindow.windowNumber,
                    context: nil, eventNumber: 0, trackingNumber: 0, userData: nil)!
                : NSEvent.mouseEvent(with: type, location: point, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: sheetWindow.windowNumber,
                    context: nil, eventNumber: 0, clickCount: 0, pressure: 0)!
            p.trackPointer(ev)
        }
        sheetEvent(.mouseMoved, sheetSvg.convert(NSPoint(x: 70, y: 30), to: nil))
        XCTAssertEqual(log, ["s+", "g+", "a+"])
        XCTAssertEqual(p.svgCursorName, "crosshair")
        sheetEvent(.mouseMoved, sheetSvg.convert(NSPoint(x: 30, y: 70), to: nil))
        XCTAssertEqual(log, ["s+", "g+", "a+", "a-", "b+"])
        XCTAssertEqual(p.svgCursorName, "pointer")
        sheetEvent(.mouseExited, NSPoint(x: -20, y: -20))
        XCTAssertEqual(log, ["s+", "g+", "a+", "a-", "b+", "b-", "g-", "s-"])
        XCTAssertTrue(p.hoveredSvg.isEmpty)
        XCTAssertTrue(p.hoveredNodes.isEmpty)

        // 4. Agent hover inside a sheet retains `agentPointerWindow`, so scene reconciliation,
        // `pointerOver`, and scroll-rest main-window exit all consult the sheet window rather than `viewport.window`.
        let agent = Agent(session: session)
        log.removeAll()
        let rSheet = agent.tap(["id": 8, "hover": true, "at": [70.0, 30.0]])
        XCTAssertNil(rSheet["error"], "\(rSheet)")
        XCTAssertTrue(p.agentPointerWindow === sheetWindow, "agent hover in sheet records sheetWindow")
        XCTAssertEqual(log, ["s+", "g+", "a+"])
        XCTAssertEqual(p.pointerOver(sheetSvg), true, "pointerOver hit-tests the sheet window")
        XCTAssertEqual(p.pointerOver(try XCTUnwrap(p.views[2])), false, "pointerOver must not hit-test viewport.window with sheet coordinates")

        // Swap the sheet scene so slice B covers (70, 30) instead of slice A: reconciliation must re-hit-test `sheetWindow`.
        let sheetSwapped: [String: Any] = ["box": [0, 0, 120, 100], "t": identity, "els": [
            ["id": 10, "n": 10, "hv": 1, "g": 1, "o": 1, "c": [
                shape(["id": 12, "n": 12, "hv": 1, "p": rect(10, 10, 80, 80), "cu": "pointer"]),
            ]],
        ]]
        p.apply(wireBatch([["op": "svg", "id": 8, "scene": sheetSwapped]]))
        XCTAssertTrue(p.followPending, "scene update in sheet schedules resting-pointer reconciliation")
        p.hoverUnderPointer()
        XCTAssertEqual(log, ["s+", "g+", "a+", "a-", "b+"], "reconciliation hit-tests the sheet window, not viewport.window")
        XCTAssertEqual(p.svgCursorName, "pointer")

        // While `scrollRestFollow` is active and `window` still owns `pointerWindow`, a main-window `.mouseExited`
        // must NOT return early when `restingPointer(frontmost: true)` belongs to the sheet window.
        let mainView = try XCTUnwrap(p.views[2])
        mainView.handlers.insert("hover")
        p.pointerWindow = window
        p.hoveredNodes = [mainView]; p.hovered = mainView
        let rest = DispatchWorkItem {}
        p.scrollRestFollow = rest
        let mainExit = NSEvent.enterExitEvent(
            with: .mouseExited, location: NSPoint(x: -10, y: -10), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, trackingNumber: 0, userData: nil)!
        p.trackPointer(mainExit)
        rest.cancel(); p.scrollRestFollow = nil
        XCTAssertFalse(p.hoveredNodes.contains { $0 === mainView }, "main-window mouseExited must end main hover when resting pointer is in a sheet/popover")
        p.setAgentPointer(nil)

        // 5. Closing a sheet while hovering a cursor-only SVG shape or an inline hover run clears both cursor and inline hover.
        let sheetBox = try XCTUnwrap(p.views[7])
        p.apply(wireBatch([
            ["op": "create", "id": 15, "kind": "text", "style": ["font_size": 16.0]],
            ["op": "children", "id": 7, "ids": [8, 15]],
            ["op": "frame", "id": 15, "x": 10, "y": 100, "w": 120, "h": 24],
            ["op": "paragraph", "id": 15, "runs": [
                ["id": 16, "parent": 15, "paint": true, "props": ["text": "Sheet link"], "style": ["font_size": 16.0], "handlers": ["hover"]],
            ]],
        ]))
        let cursorOnlyScene: [String: Any] = ["box": [0, 0, 120, 100], "t": identity, "els": [
            shape(["id": 17, "n": 17, "p": rect(10, 10, 80, 80), "cu": "pointer"]),
        ]]
        p.apply(wireBatch([["op": "svg", "id": 8, "scene": cursorOnlyScene]]))
        sheetBox.handlers.remove("hover")
        sheetSvg.handlers.remove("hover")
        sheetEvent(.mouseMoved, sheetSvg.convert(NSPoint(x: 40, y: 40), to: nil))
        XCTAssertEqual(p.svgCursorName, "pointer")
        XCTAssertNotNil(p.dynamicCursor)
        p.clearHover(in: sheetWindow)
        XCTAssertNil(p.svgCursorName, "closing a sheet must clear dynamic SVG cursor")
        XCTAssertNil(p.dynamicCursor, "closing a sheet must clear dynamic cursor")

        let sheetPara = try XCTUnwrap(p.views[15])
        let sheetRunRect = try XCTUnwrap(sheetPara.inlineRects(try XCTUnwrap(p.inlineText(16))).first)
        var inlineLog: [String] = []
        p.onHover = { id, over in inlineLog.append("\(id)\(over ? "+" : "-")") }
        sheetEvent(.mouseMoved, sheetPara.convert(NSPoint(x: sheetRunRect.midX, y: sheetRunRect.midY), to: nil))
        XCTAssertEqual(p.hoveredInline, 16)
        p.clearHover(in: sheetWindow)
        XCTAssertNil(p.hoveredInline, "closing a sheet must clear inline hover in that window")
        XCTAssertEqual(inlineLog, ["16+", "16-"])
        p.dialogs.reset()

        // 6. Cross-window `.mouseExited` between `viewport.window` and an overlapping non-modal popover
        // must not evict the active window's hover in either direction.
        window.setFrameOrigin(NSPoint(x: 200, y: 200))
        let popScene: [String: Any] = ["box": [0, 0, 100, 80], "t": identity, "els": [
            shape(["id": 24, "n": 24, "hv": 1, "p": rect(0, 0, 100, 80), "cu": "pointer"]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 20, "kind": "button", "props": ["popovertarget": "pop-svg"]],
            ["op": "create", "id": 21, "kind": "view", "props": ["popover": "auto", "id": "pop-svg"]],
            ["op": "create", "id": 22, "kind": "svg", "handlers": ["hover"]],
            ["op": "svg", "id": 22, "scene": popScene],
            ["op": "children", "id": 21, "ids": [22]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6, 7, 20, 21]],
            ["op": "frame", "id": 20, "x": 220, "y": 10, "w": 60, "h": 24],
            ["op": "frame", "id": 21, "x": 0, "y": 0, "w": 100, "h": 80],
            ["op": "frame", "id": 22, "x": 0, "y": 0, "w": 100, "h": 80],
        ]))
        p.press(20)
        let popSvg = try XCTUnwrap(p.views[22])
        let popWindow = try XCTUnwrap(popSvg.window)
        XCTAssertTrue(popWindow !== window && p.hosts(popWindow), "popover opens in a separate hosted window")
        func popEvent(_ type: NSEvent.EventType, _ point: NSPoint) {
            let ev: NSEvent = type == .mouseExited
                ? NSEvent.enterExitEvent(with: .mouseExited, location: point, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: popWindow.windowNumber,
                    context: nil, eventNumber: 0, trackingNumber: 0, userData: nil)!
                : NSEvent.mouseEvent(with: type, location: point, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: popWindow.windowNumber,
                    context: nil, eventNumber: 0, clickCount: 0, pressure: 0)!
            p.trackPointer(ev)
        }
        p.onHover = nil
        p.setHoverPath([])
        mainView.handlers.insert("hover")
        let unobstructedMainPt = mainView.convert(NSPoint(x: 150, y: 50), to: nil)
        // (a) Popover enters first (`pointerWindow = popWindow`), then main delivers `.mouseExited` inside `viewport.bounds`.
        popEvent(.mouseMoved, popSvg.convert(NSPoint(x: 40, y: 40), to: nil))
        XCTAssertTrue(p.pointerWindow === popWindow)
        XCTAssertEqual(p.hoveredSvg, [24])
        let mainOccludedExit = NSEvent.enterExitEvent(
            with: .mouseExited, location: unobstructedMainPt, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, trackingNumber: 0, userData: nil)!
        p.trackPointer(mainOccludedExit)
        XCTAssertTrue(p.pointerWindow === popWindow, "stale main-window mouseExited must not steal pointerWindow from active popover")
        XCTAssertEqual(p.hoveredSvg, [24], "stale main-window mouseExited must keep popover SVG hover active")
        XCTAssertFalse(p.hoveredNodes.contains { $0 === mainView }, "occluded main view must not enter")

        // (b) Main enters first (`pointerWindow = window`), then popover delivers `.mouseExited` outside popover.
        let mainEnter = NSEvent.mouseEvent(
            with: .mouseMoved, location: unobstructedMainPt, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 0, pressure: 0)!
        p.trackPointer(mainEnter)
        XCTAssertTrue(p.pointerWindow === window)
        XCTAssertTrue(p.hoveredNodes.contains { $0 === mainView })
        popEvent(.mouseExited, NSPoint(x: -20, y: -20))
        XCTAssertTrue(p.pointerWindow === window, "stale popover mouseExited must not clear main pointerWindow")
        XCTAssertTrue(p.hoveredNodes.contains { $0 === mainView }, "stale popover mouseExited must not clear main hover")

        // (c) Main holds `pointerWindow` and delivers `.mouseExited` at a screen point covered by `popWindow`
        // BEFORE `popWindow` receives `.mouseEntered`: hand off to `popWindow` instead of re-entering occluded `mainView`.
        let popTargetWin = popSvg.convert(NSPoint(x: 40, y: 40), to: nil)
        let popTargetScreen = popWindow.convertPoint(toScreen: popTargetWin)
        let mainCrossLoc = window.convertPoint(fromScreen: popTargetScreen)
        let mainCrossExit = NSEvent.enterExitEvent(
            with: .mouseExited, location: mainCrossLoc, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, trackingNumber: 0, userData: nil)!
        p.trackPointer(mainCrossExit)
        XCTAssertTrue(p.pointerWindow === popWindow)
        XCTAssertEqual(p.hoveredSvg, [24], "main-window mouseExited under overlapping popover hands off hover to popover")
        XCTAssertFalse(p.hoveredNodes.contains { $0 === mainView })
        p.menus.reset()
    }

    func testMacOverflowSvgAnimationFollowAndLeaveReentrancy() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "svg-mac-r5")
        defer { session.destroy() }
        let p = session.presenter
        let window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 260, height: 160),
                               styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        window.orderFrontRegardless()
        defer { window.orderOut(nil); window.close(); NSCursor.arrow.set() }

        // 1. Unclipped `overflow="visible"` SVG (100pt wide) claims out-of-box hits at x=110 and expands tracking area.
        let overflowScene: [String: Any] = ["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 11, "n": 11, "hv": 1, "p": rect(90, 10, 30, 80), "cu": "pointer"]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "svg", "style": ["overflow_x": "visible", "overflow_y": "visible"]],
            ["op": "svg", "id": 2, "scene": overflowScene],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 260.0, "h": 160.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
        ]))
        p.viewport.layoutSubtreeIfNeeded()
        let svgView = try XCTUnwrap(p.views[2])
        let content = try XCTUnwrap(window.contentView)
        func hitAt(_ local: NSPoint) -> NSView? {
            let pt = svgView.convert(local, to: nil)
            return content.hitTest(content.superview?.convert(pt, from: nil) ?? pt)
        }
        XCTAssertTrue(hitAt(NSPoint(x: 110, y: 50)) === svgView, "unclipped SVG claims out-of-box hit at x=110")
        XCTAssertTrue(hitAt(NSPoint(x: 130, y: 50)) === p.views[1], "empty space past painted shape falls through")
        XCTAssertTrue(svgView.trackingAreas.contains { !$0.options.contains(.inVisibleRect) && $0.rect.contains(NSPoint(x: 110, y: 50)) },
                      "unclipped SVG tracking area must cover overflowing painted extent")
        var log: [String] = []
        p.onHover = { id, over in log.append("\(id)\(over ? "+" : "-")") }
        let moveOver = NSEvent.mouseEvent(with: .mouseMoved, location: svgView.convert(NSPoint(x: 110, y: 50), to: nil),
            modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 0, pressure: 0)!
        p.trackPointer(moveOver)
        XCTAssertEqual(log, ["11+"])
        XCTAssertEqual(p.svgCursorName, "pointer")
        let clippedOverflow = overflowScene.merging(["clip": 1]) { _, new in new }
        p.apply(wireBatch([
            ["op": "style", "id": 2, "style": ["overflow_x": "hidden", "overflow_y": "hidden"]],
            ["op": "svg", "id": 2, "scene": clippedOverflow],
        ]))
        XCTAssertTrue(hitAt(NSPoint(x: 110, y: 50)) === p.views[1], "clipped SVG refuses out-of-box hit at x=110")

        // 2. Resting mouse over a Core Animation translating shape keeps `followLink` active until completion,
        // sends leave + resets cursor as the shape moves away, and pauses once finished (opacity-only pauses immediately).
        p.setHoverPath([])
        p.apply(wireBatch([
            ["op": "style", "id": 2, "style": ["overflow_x": "visible", "overflow_y": "visible"]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 220.0, "h": 100.0],
        ]))
        let start = CACurrentMediaTime() - ExactEnv.t0
        let slideScene: [String: Any] = ["box": [0, 0, 220, 100], "t": identity, "els": [
            shape(["id": 21, "n": 21, "hv": 1, "p": rect(0, 10, 50, 50), "cu": "pointer",
                   "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                       "id": "slide", "k": "transform.translation.x", "v": [0.0, 0.0, 120.0], "t": [0.0, 0.5, 1.0],
                       "d": 60.0, "n": 1.0, "fill": 3, "s": start, "dl": 0.0,
                   ]]]]),
        ]]
        log.removeAll()
        p.apply(wireBatch([["op": "svg", "id": 2, "scene": slideScene]]))
        CATransaction.flush()
        let svgRoot = try XCTUnwrap(svgView.layer?.sublayers?.first { $0.name == SvgLink.rootName })
        p.setAgentPointer(svgView.convert(NSPoint(x: 20, y: 35), to: nil), in: window)
        p.hoverUnderPointer()
        XCTAssertEqual(log, ["21+"]); XCTAssertEqual(p.svgCursorName, "pointer"); XCTAssertTrue(p.followPending)
        svgRoot.timeOffset = 50.0; CATransaction.flush(); p.hoverUnderPointer()
        XCTAssertEqual(log, ["21+", "21-"]); XCTAssertNil(p.svgCursorName); XCTAssertTrue(p.followPending)
        svgRoot.timeOffset = 61.0; CATransaction.flush(); p.hoverUnderPointer()
        XCTAssertEqual(log, ["21+", "21-"]); XCTAssertNil(p.svgCursorName); XCTAssertFalse(p.followPending)
        svgRoot.timeOffset = 0.0
        let fadeStart = CACurrentMediaTime() - ExactEnv.t0
        p.apply(wireBatch([["op": "svg", "id": 2, "scene": ["box": [0, 0, 220, 100], "t": identity, "els": [
            shape(["id": 22, "n": 22, "hv": 1, "p": rect(0, 10, 50, 50), "a": [[
                "id": "fade", "k": "opacity", "v": [1.0, 0.2], "t": [0.0, 1.0],
                "d": 1.0, "n": 1.0, "fill": 3, "s": fadeStart, "dl": 0.0,
            ]]]),
        ]]]]))
        p.hoverUnderPointer()
        XCTAssertFalse(p.followPending, "opacity-only animation cannot change hit geometry and must pause followLink")

        // 3. `leaveSvgHover` must not fire stale ancestor leaves if the inner callback destroys or renews the `<svg>`.
        let nestedScene: [String: Any] = ["box": [0, 0, 100, 100], "t": identity, "els": [
            ["id": 30, "n": 30, "hv": 1, "g": 1, "o": 1, "c": [shape(["id": 31, "n": 31, "hv": 1, "p": rect(0, 0, 80, 80)])]],
        ]]
        for mode in ["renew", "destroy"] {
            if p.views[2] == nil {
                p.apply(wireBatch([
                    ["op": "create", "id": 2, "kind": "svg"], ["op": "children", "id": 1, "ids": [2]],
                    ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
                ]))
            }
            p.apply(wireBatch([["op": "svg", "id": 2, "scene": nestedScene]]))
            p.onHover = nil
            p.setHoverPath([])
            p.setHoverPath([], svg: [31, 30], svgOwner: 2)
            var leaveLog: [String] = []
            p.onHover = { id, over in
                leaveLog.append("\(id)\(over ? "+" : "-")")
                if id == 31, !over {
                    let ops: [[String: Any]] = mode == "renew"
                        ? [["op": "renew", "id": 2]]
                        : [["op": "children", "id": 1, "ids": []], ["op": "destroy", "id": 2]]
                    p.apply(wireBatch(ops))
                }
            }
            p.setHoverPath([])
            XCTAssertEqual(leaveLog, ["31-"], "\(mode) during inner SVG leave must not fire stale ancestor leave")
            XCTAssertTrue(p.hoveredSvg.isEmpty)
        }
    }
    #endif

    /// Core Animation presentation geometry drives SVG hit testing, hover, and cursor mid-animation (LLP 1055.000 D17).
    func testAnimatedSvgShapesHitAtPresentationGeometry() throws {
        let session = ExactApp.shared.makeSession(label: "svg-animated-hit")
        defer { session.destroy() }
        let p = session.presenter
        #if os(macOS)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 200, height: 120),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = p.viewport
        p.viewport.frame = NSRect(x: 0, y: 0, width: 200, height: 120)
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        #else
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 120))
        window.rootViewController = UIViewController()
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        #endif

        // A small 10-radius circle centred at model position (20, 30), animated along `cx` (`position.x`)
        // from 20 to 80 and paused at 0.5 s (presented centre = (50, 30)).
        let disc: [Double] = [0, 10, 0, 2, 10, 5.523, 5.523, 10, 0, 10,
                              2, -5.523, 10, -10, 5.523, -10, 0,
                              2, -10, -5.523, -5.523, -10, 0, -10,
                              2, 5.523, -10, 10, -5.523, 10, 0, 3]
        let animCx: [[String: Any]] = [[
            "id": "cx", "k": "position.x", "v": [20.0, 80.0], "t": [0.0, 1.0],
            "d": 1.0, "n": 1.0, "fill": 3, "s": 0.0, "dl": 0.0, "h": 0.5,
        ]]
        // A rect at model [10..30, 60..80] wrapped with animated `transform.translation.x` 0 -> 60 paused at 0.5 s (+30 -> [40..60]).
        let animTx: [String: Any] = [
            "o": [0, 0], "i": identity, "m": identity,
            "a": [[
                "id": "tx", "k": "transform.translation.x", "v": [0.0, 60.0], "t": [0.0, 1.0],
                "d": 1.0, "n": 1.0, "fill": 3, "s": 0.0, "dl": 0.0, "h": 0.5,
            ]],
        ]
        let animTri: [Double] = [0, 80, 60, 1, 120, 60, 1, 120, 100, 3]
        let animatedScene: [String: Any] = ["box": [0, 0, 200, 110], "t": identity, "els": [
            shape(["id": 11, "n": 11, "h": 1, "hv": 1, "p": disc, "pos": [20, 30], "a": animCx, "cu": "pointer"]),
            shape(["id": 12, "n": 12, "h": 1, "hv": 1, "p": rect(10, 60, 20, 20), "tf": animTx, "cu": "grab"]),
            shape(["id": 13, "n": 13, "h": 1, "hv": 1, "p": animTri, "hp": [0, 0, 1], "tf": animTx, "cu": "crosshair"]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "svg"],
            ["op": "svg", "id": 2, "scene": animatedScene],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 120.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 160.0, "h": 100.0],
        ]))
        CATransaction.flush()
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
        let svg = try XCTUnwrap(p.svg)
        // Animated `cx` (`position.x`): presented at (50, 30), NOT model (20, 30).
        let atPresented = svg.pointerHit(2, at: CGPoint(x: 50, y: 30))
        XCTAssertEqual(atPresented.hover, [11], "hover hits circle at presented cx=50")
        XCTAssertEqual(atPresented.cursor, "pointer", "cursor hits circle at presented cx=50")
        XCTAssertEqual(svg.target(2, at: CGPoint(x: 50, y: 30)), 11, "press hits circle at presented cx=50")
        XCTAssertTrue(svg.hits(2, at: CGPoint(x: 50, y: 30)))
        XCTAssertEqual(svg.pointerHit(2, at: CGPoint(x: 20, y: 30)).hover, [], "circle no longer hits at model cx=20")
        XCTAssertNil(svg.target(2, at: CGPoint(x: 20, y: 30)))

        // Animated wrapper `transform.translation.x`: presented at [40..60, 60..80], NOT model [10..30].
        let atTranslated = svg.pointerHit(2, at: CGPoint(x: 50, y: 70))
        XCTAssertEqual(atTranslated.hover, [12], "hover hits translated rect at presented x=50")
        XCTAssertEqual(atTranslated.cursor, "grab", "cursor hits translated rect at presented x=50")
        // Animated `pointer-events="bounding-box"` triangle shifted by +30: presented bbox is [110..150, 60..100].
        let atAnimBb = svg.pointerHit(2, at: CGPoint(x: 112, y: 95))
        XCTAssertEqual(atAnimBb.hover, [13], "bounding-box hits translated triangle at presented bbox corner (112,95)")
        XCTAssertEqual(atAnimBb.cursor, "crosshair")
        XCTAssertEqual(svg.pointerHit(2, at: CGPoint(x: 82, y: 95)).hover, [], "bounding-box no longer hits at model corner (82,95)")
        XCTAssertEqual(svg.pointerHit(2, at: CGPoint(x: 20, y: 70)).hover, [], "translated rect misses at model x=20")
    }

    #if os(iOS)
    final class FakeHover: UIHoverGestureRecognizer {
        var phase = UIGestureRecognizer.State.began
        var point = CGPoint.zero
        override var state: UIGestureRecognizer.State { get { phase } set {} }
        override func location(in view: UIView?) -> CGPoint { point }
    }

    func testIOSPresenterSvgShapeHoverGestureAndAgent() throws {
        let session = ExactApp.shared.makeSession(label: "svg-hover-ios")
        defer { session.destroy() }
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 220))
        window.rootViewController = UIViewController()
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        let triA: [Int] = [0, 10, 10, 1, 90, 10, 1, 90, 90, 3]
        let triB: [Int] = [0, 10, 10, 1, 10, 90, 1, 90, 90, 3]
        let g: [String: Any] = ["id": 10, "n": 10, "hv": 1, "g": 1, "o": 1, "c": [
            shape(["id": 11, "n": 11, "hv": 1, "p": triA]),
            shape(["id": 12, "n": 12, "hv": 1, "p": triB]),
        ]]
        let shadow = shape(["id": 21, "n": 99, "p": rect(140, 10, 30, 30)]).filter { $0.key != "h" }
        let useEl: [String: Any] = ["id": 20, "n": 20, "hv": 1, "g": 1, "o": 1, "c": [shadow]]
        let sceneSpec: [String: Any] = ["box": [0, 0, 200, 100], "t": identity, "els": [g, useEl]]

        // Outer svg has no hover handler: inner shape hover still installs UIHoverGestureRecognizer.
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "svg"],
            ["op": "svg", "id": 2, "scene": sceneSpec],
            ["op": "create", "id": 3, "kind": "view", "handlers": ["hover"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 220],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 200, "h": 100],
            ["op": "frame", "id": 3, "x": 0, "y": 110, "w": 200, "h": 50],
        ]))
        let svgView = try XCTUnwrap(p.views[2])
        XCTAssertNotNil(svgView.hoverRecognizer, "inner shape hover installs UIHoverGestureRecognizer")

        // Removing inner hoverable shapes drops the hover recognizer.
        p.apply(wireBatch([["op": "svg", "id": 2, "scene": ["box": [0, 0, 200, 100], "t": identity, "els": [Any]()]]]))
        XCTAssertNil(svgView.hoverRecognizer)

        // Restore inner hoverable shapes and add outer svg hover handler.
        svgView.handlers = ["hover"]
        p.apply(wireBatch([["op": "svg", "id": 2, "scene": sceneSpec]]))
        XCTAssertNotNil(svgView.hoverRecognizer)

        var log: [String] = []
        let names: [UInt32: String] = [2: "s", 3: "other", 10: "g", 11: "a", 12: "b", 20: "u"]
        p.onHover = { id, over in log.append("\(names[id] ?? "#\(id)")\(over ? "+" : "-")") }

        let gesture = FakeHover()
        func send(_ phase: UIGestureRecognizer.State, _ pt: CGPoint) {
            gesture.phase = phase; gesture.point = pt
            svgView.hovering(gesture)
        }
        send(.began, CGPoint(x: 70, y: 30))
        send(.changed, CGPoint(x: 30, y: 70))
        send(.changed, CGPoint(x: 5, y: 5))
        send(.changed, CGPoint(x: 155, y: 25))
        send(.ended, CGPoint(x: 155, y: 25))
        XCTAssertEqual(log, ["s+", "g+", "a+", "a-", "b+", "b-", "g-", "u+", "u-", "s-"])
        XCTAssertTrue(p.hoveredSvg.isEmpty)
        XCTAssertNil(p.hovered)

        // Agent hover across shapes and onto sibling box.
        log.removeAll()
        let agent = Agent(session: session)
        let box = agent.box(svgView)
        let r1 = agent.tap(["id": 2, "hover": true, "x": Double(box.minX + 70), "y": Double(box.minY + 30)])
        XCTAssertNil(r1["error"], "\(r1)")
        let r2 = agent.tap(["id": 2, "hover": true, "at": [30.0, 70.0]])
        XCTAssertNil(r2["error"], "\(r2)")
        let r3 = agent.tap(["id": 3, "hover": true])
        XCTAssertNil(r3["error"], "\(r3)")
        XCTAssertEqual(log, ["s+", "g+", "a+", "a-", "b+", "b-", "g-", "s-", "other+"])

        // `pointer-events: none` on `<svg>` passes through outside shapes and hits inner shapes.
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["pointer_events": "none"]]]))
        XCTAssertTrue(p.viewport.hitTest(CGPoint(x: 5, y: 5), with: nil) === p.views[1])
        XCTAssertTrue(p.viewport.hitTest(CGPoint(x: 30, y: 70), with: nil) === svgView)
    }

    func testIOSHoverParentPaddingSiblingOrderingAndSceneReconcile() throws {
        let session = ExactApp.shared.makeSession(label: "svg-hover-ios-edge")
        defer { session.destroy() }
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 260))
        window.rootViewController = UIViewController()
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        let sceneA: [String: Any] = ["box": [0, 0, 120, 80], "t": identity, "els": [
            shape(["id": 11, "n": 11, "hv": 1, "p": rect(10, 10, 60, 60)]),
        ]]
        let sceneB: [String: Any] = ["box": [0, 0, 120, 80], "t": identity, "els": [
            shape(["id": 12, "n": 12, "hv": 1, "p": rect(10, 10, 60, 60)]),
        ]]
        let scene2: [String: Any] = ["box": [0, 0, 120, 80], "t": identity, "els": [
            shape(["id": 21, "n": 21, "hv": 1, "p": rect(10, 10, 60, 60)]),
        ]]

        // `<div id=card hover>` wraps `<svg id=s1 hover>` with padding on the right;
        // siblings `<svg id=s2 hover>` and `<div id=other hover>` sit below.
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["hover"]],
            ["op": "create", "id": 3, "kind": "svg", "handlers": ["hover"]],
            ["op": "svg", "id": 3, "scene": sceneA],
            ["op": "create", "id": 4, "kind": "svg", "handlers": ["hover"]],
            ["op": "svg", "id": 4, "scene": scene2],
            ["op": "create", "id": 5, "kind": "view", "handlers": ["hover"]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2, 4, 5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 260],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 200, "h": 100],
            ["op": "frame", "id": 3, "x": 10, "y": 10, "w": 120, "h": 80],
            ["op": "frame", "id": 4, "x": 0, "y": 110, "w": 120, "h": 80],
            ["op": "frame", "id": 5, "x": 140, "y": 110, "w": 120, "h": 80],
        ]))

        let card = try XCTUnwrap(p.views[2])
        let svg1 = try XCTUnwrap(p.views[3])
        let svg2 = try XCTUnwrap(p.views[4])
        let other = try XCTUnwrap(p.views[5])
        var log: [String] = []
        let names: [UInt32: String] = [2: "card", 3: "s1", 4: "s2", 5: "other", 11: "a", 12: "b", 21: "c"]
        p.onHover = { id, over in log.append("\(names[id] ?? "#\(id)")\(over ? "+" : "-")") }

        let g = FakeHover()
        func send(_ view: NodeView, _ phase: UIGestureRecognizer.State, _ local: CGPoint) {
            g.phase = phase; g.point = local
            view.hovering(g)
        }

        // 1. Enter `a` inside `s1` inside `card`, then ancestor `card` recognizer fires at the same point: must not clobber `a`/`s1`.
        send(svg1, .began, CGPoint(x: 30, y: 30))
        XCTAssertEqual(log, ["card+", "s1+", "a+"])
        send(card, .changed, CGPoint(x: 40, y: 40)) // same window point (40, 40)
        XCTAssertEqual(log, ["card+", "s1+", "a+"], "ancestor recognizer must not clobber descendant SVG hover")

        // 2. Resting pointer reconciles automatically when the chart updates slice A -> slice B under the same point.
        p.apply(wireBatch([["op": "svg", "id": 3, "scene": sceneB]]))
        XCTAssertEqual(log, ["card+", "s1+", "a+", "a-", "b+"], "scene update under resting pointer must transition A -> B")

        // 3. Moving off `s1` into `card`'s right padding leaves `b` and `s1` while keeping `card` hovered.
        send(svg1, .ended, CGPoint(x: 160, y: 30)) // window (170, 40): outside s1, inside card padding
        XCTAssertEqual(log, ["card+", "s1+", "a+", "a-", "b+", "b-", "s1-"], "parent card must stay hovered on its padding")

        // 4. Sibling race: `s2` begins before `s1` ends, and `other` begins before `s2` ends.
        log.removeAll()
        send(svg1, .began, CGPoint(x: 30, y: 30))
        XCTAssertEqual(log, ["s1+", "b+"])
        send(svg2, .began, CGPoint(x: 30, y: 30))
        send(svg1, .ended, CGPoint(x: 30, y: 30)) // stale exit from s1 after s2 already began
        XCTAssertEqual(log, ["s1+", "b+", "b-", "s1-", "card-", "s2+", "c+"], "stale s1 exit must not clobber s2")
        XCTAssertEqual(p.hoveredSvg, [21])
        XCTAssertEqual(p.hoveredSvgOwner, 4)

        log.removeAll()
        send(other, .began, CGPoint(x: 20, y: 20))
        send(svg2, .ended, CGPoint(x: 30, y: 30)) // stale exit from s2 after other already began
        XCTAssertEqual(log, ["c-", "s2-", "other+"], "stale s2 exit must not clobber sibling box")
        XCTAssertTrue(p.hovered === other)
    }

    func testIOSInlineHoverReconcileAndPartialExitClearsTracking() throws {
        let session = ExactApp.shared.makeSession(label: "svg-hover-ios-inline-partial")
        defer { session.destroy() }
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 260))
        window.rootViewController = UIViewController()
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        let sceneOn: [String: Any] = ["box": [0, 0, 120, 80], "t": identity, "els": [
            shape(["id": 11, "n": 11, "hv": 1, "p": rect(10, 10, 60, 60), "f": red]),
        ]]
        let sceneOff: [String: Any] = ["box": [0, 0, 120, 80], "t": identity, "els": [
            shape(["id": 11, "n": 11, "hv": 1, "p": rect(10, 10, 60, 60), "f": [59, 130, 246, 255]]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["hover"]],
            ["op": "create", "id": 3, "kind": "svg", "handlers": ["hover"]],
            ["op": "svg", "id": 3, "scene": sceneOff],
            ["op": "create", "id": 4, "kind": "text", "handlers": ["hover"]],
            ["op": "create", "id": 5, "kind": "view"],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2, 4, 5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 260],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 200, "h": 100],
            ["op": "frame", "id": 3, "x": 10, "y": 10, "w": 120, "h": 80],
            ["op": "frame", "id": 4, "x": 10, "y": 110, "w": 200, "h": 40],
            ["op": "frame", "id": 5, "x": 10, "y": 160, "w": 100, "h": 30],
        ]))
        var runStyle = InlineStyle()
        try runStyle.set("font_size", .number(18))
        p.applyParagraph(4, [
            InlineText(id: 40, parent: 4, props: ["text": "#slice"], style: runStyle, handlers: ["hover"], paints: true),
            InlineText(id: 41, parent: 4, props: ["text": " label"], style: runStyle, handlers: [], paints: true),
        ])
        let card = try XCTUnwrap(p.views[2])
        let svgView = try XCTUnwrap(p.views[3])
        let para = try XCTUnwrap(p.views[4])
        let runRect = try XCTUnwrap(para.inlineRects(try XCTUnwrap(p.inlineText(40))).first)
        let runLocal = CGPoint(x: runRect.midX, y: runRect.midY)

        var log: [String] = []
        let names: [UInt32: String] = [2: "card", 3: "s", 4: "p", 11: "a", 40: "span"]
        var reactSlice = false
        var reactSpan = false
        p.onHover = { id, over in
            log.append("\(names[id] ?? "#\(id)")\(over ? "+" : "-")")
            if id == 11, reactSlice {
                p.apply(wireBatch([["op": "svg", "id": 3, "scene": over ? sceneOn : sceneOff]]))
            }
            if id == 40, over, reactSpan {
                // Resizing a sibling schedules `reconcileHover()` on the resting pointer.
                p.apply(wireBatch([["op": "frame", "id": 5, "x": 10, "y": 160, "w": 140, "h": 30]]))
            }
        }

        let g = FakeHover()
        func send(_ view: NodeView, _ phase: UIGestureRecognizer.State, _ local: CGPoint) {
            g.phase = phase; g.point = local
            view.hovering(g)
        }

        // 1. Inline hover whose callback triggers a `.frame` update must stay hovered through `reconcileHover()`,
        // and keeps its hoverable paragraph ancestor hovered too.
        reactSpan = true
        send(para, .began, runLocal)
        XCTAssertEqual(log, ["p+", "span+"], "layout reconciliation must not end active inline hover")
        XCTAssertEqual(p.hoveredInline, 40)
        // An unrelated sibling resize while resting on the inline run must also keep it hovered.
        p.apply(wireBatch([["op": "frame", "id": 5, "x": 10, "y": 160, "w": 180, "h": 30]]))
        XCTAssertEqual(log, ["p+", "span+"])
        XCTAssertEqual(p.hoveredInline, 40)
        reactSpan = false

        // 2. Moving from a reactive SVG slice (whose leave updates `.svg`) onto an inline hover run enters the run.
        log.removeAll()
        reactSlice = true
        send(svgView, .began, CGPoint(x: 30, y: 30))
        XCTAssertEqual(log, ["span-", "p-", "card+", "s+", "a+"])
        log.removeAll()
        send(para, .began, runLocal)
        XCTAssertEqual(log, ["a-", "s-", "card-", "p+", "span+"], "reactive slice leave must not abort entering inline run")
        XCTAssertEqual(p.hoveredInline, 40)
        XCTAssertTrue(p.hoveredSvg.isEmpty)

        // 3. Partial exit (`.cancelled` on `<svg>` while parent `card`'s recognizer stays active, or `presenter.hover(svg, false)`)
        // must clear `hoverTrack.point` so a leave-triggered `.svg` op does NOT re-enter the left slice.
        log.removeAll()
        let activeParent = FakeHover()
        activeParent.phase = .changed
        card.hoverRecognizer = activeParent
        send(svgView, .began, CGPoint(x: 30, y: 30))
        XCTAssertEqual(log, ["span-", "p-", "card+", "s+", "a+"])
        log.removeAll()
        send(svgView, .cancelled, CGPoint(x: 30, y: 30))
        XCTAssertEqual(log, ["a-", "s-"], "cancelled SVG hover must not re-enter slice via stale hoverTrack.point")
        XCTAssertTrue(p.hoveredSvg.isEmpty)
        XCTAssertEqual(p.hoveredNodes.map(\.id), [2])

        // Same for `presenter.hover(svgView, false)` while parent `card` stays hovered.
        log.removeAll()
        send(svgView, .began, CGPoint(x: 30, y: 30))
        XCTAssertEqual(log, ["s+", "a+"])
        log.removeAll()
        p.hover(svgView, false)
        XCTAssertEqual(log, ["a-", "s-"], "presenter.hover(svg, false) must clear hoverTrack.point before leave-triggered reconcile")
        XCTAssertTrue(p.hoveredSvg.isEmpty)
        XCTAssertEqual(p.hoveredNodes.map(\.id), [2])

        // 4. Agent hover aimed at an inline run's point enters the inline run and its hoverable paragraph.
        log.removeAll()
        reactSlice = false
        let agent = Agent(session: session)
        let rInline = agent.tap(["id": 4, "hover": true, "at": [Double(runLocal.x), Double(runLocal.y)]])
        XCTAssertNil(rInline["error"], "\(rInline)")
        XCTAssertEqual(p.hoveredInline, 40)
        XCTAssertEqual(log, ["card-", "p+", "span+"])
    }

    func testIOSSharedCardAcrossSvgToInlineReentrancyAndPlainSiblingExit() throws {
        let session = ExactApp.shared.makeSession(label: "svg-hover-ios-shared-card")
        defer { session.destroy() }
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 280))
        window.rootViewController = UIViewController()
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        let chartScene: [String: Any] = ["box": [0, 0, 100, 80], "t": identity, "els": [
            shape(["id": 11, "n": 11, "hv": 1, "p": rect(0, 0, 100, 80), "f": red]),
        ]]
        let wideChartScene: [String: Any] = ["box": [0, 0, 180, 80], "t": identity, "els": [
            shape(["id": 11, "n": 11, "hv": 1, "p": rect(0, 0, 180, 80), "f": red]),
        ]]
        // card(2, hover) holds svg(3, hover) + legend text(4, inline hover span 40);
        // plainSibling(5, NO hover) sits outside card beside chart.
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["hover"]],
            ["op": "create", "id": 3, "kind": "svg", "handlers": ["hover"]],
            ["op": "svg", "id": 3, "scene": chartScene],
            ["op": "create", "id": 4, "kind": "text"],
            ["op": "create", "id": 5, "kind": "view"],
            ["op": "children", "id": 2, "ids": [3, 4]],
            ["op": "children", "id": 1, "ids": [2, 5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 280],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 100, "h": 140],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 100, "h": 80],
            ["op": "frame", "id": 4, "x": 0, "y": 90, "w": 100, "h": 40],
            ["op": "frame", "id": 5, "x": 100, "y": 0, "w": 200, "h": 140],
        ]))
        var runStyle = InlineStyle()
        try runStyle.set("font_size", .number(18))
        p.applyParagraph(4, [
            InlineText(id: 40, parent: 4, props: ["text": "Legend"], style: runStyle, handlers: ["hover"], paints: true),
        ])
        let card = try XCTUnwrap(p.views[2])
        let svgView = try XCTUnwrap(p.views[3])
        let legend = try XCTUnwrap(p.views[4])
        let runRect = try XCTUnwrap(legend.inlineRects(try XCTUnwrap(p.inlineText(40))).first)
        let runLocal = CGPoint(x: runRect.midX, y: runRect.midY)

        var log: [String] = []
        let names: [UInt32: String] = [2: "card", 3: "s", 11: "slice", 40: "span"]
        var triggerReenterBatchOnSvgLeave = false
        p.onHover = { id, over in
            log.append("\(names[id] ?? "#\(id)")\(over ? "+" : "-")")
            if id == 3, !over, triggerReenterBatchOnSvgLeave {
                triggerReenterBatchOnSvgLeave = false
                // Applying a `.frame` batch during `svg` leave triggers `reconcileHover()` synchronously.
                p.apply(wireBatch([["op": "frame", "id": 5, "x": 100, "y": 0, "w": 210, "h": 140]]))
            }
        }
        let g = FakeHover()
        func send(_ view: NodeView, _ phase: UIGestureRecognizer.State, _ local: CGPoint) {
            g.phase = phase; g.point = local
            view.hovering(g)
        }

        // 1. Moving from SVG slice to inline legend inside the same hoverable `card` keeps `card` hovered,
        // even when leaving `svg` applies a `.frame` batch that synchronously runs `reconcileHover()`.
        send(svgView, .began, CGPoint(x: 40, y: 40))
        XCTAssertEqual(log, ["card+", "s+", "slice+"])
        log.removeAll()
        triggerReenterBatchOnSvgLeave = true
        send(legend, .began, runLocal)
        XCTAssertEqual(log, ["slice-", "s-", "span+"], "shared card must stay hovered and re-entrant reconcile must not duplicate leaves")
        XCTAssertEqual(p.hoveredInline, 40)
        XCTAssertEqual(p.hoveredNodes.map(\.id), [2])
        XCTAssertTrue(p.hovered === card, "p.hovered must keep card instead of being clobbered to nil")

        // 2. Direct `hoverInline(40)` leaving `svg` with a re-entrant `.frame` batch also guards against duplicate leaves.
        log.removeAll()
        send(svgView, .began, CGPoint(x: 40, y: 40))
        XCTAssertEqual(log, ["span-", "s+", "slice+"])
        log.removeAll()
        let winPt = legend.convert(runLocal, to: nil)
        p.hoverTrack.window = window; p.hoverTrack.point = winPt
        triggerReenterBatchOnSvgLeave = true
        p.hoverInline(40)
        XCTAssertEqual(log, ["slice-", "s-", "span+"], "leaveHoverForInline must guard re-entrancy and keep shared card")
        XCTAssertEqual(p.hoveredInline, 40)
        XCTAssertEqual(p.hoveredNodes.map(\.id), [2])
        XCTAssertTrue(p.hovered === card)

        // 3. Leaving chart for a plain sibling (no hover recognizer) clears `hoverTrack.point` so later
        // expansion of the chart over the exit coordinate does NOT falsely dispatch `hover(true)`.
        log.removeAll()
        send(svgView, .began, CGPoint(x: 40, y: 40))
        XCTAssertEqual(log, ["span-", "s+", "slice+"])
        log.removeAll()
        send(svgView, .ended, CGPoint(x: 115, y: 40))
        XCTAssertEqual(log, ["slice-", "s-", "card-"])
        XCTAssertNil(p.hoverTrack.point, "exit onto plain sibling without a hover recognizer must clear hoverTrack.point")
        log.removeAll()
        p.apply(wireBatch([
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 180, "h": 140],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 180, "h": 80],
            ["op": "svg", "id": 3, "scene": wideChartScene],
        ]))
        XCTAssertEqual(log, [], "expanding chart over old exit point on plain sibling must not fire hover(true)")
    }

    func testIOSOverflowVisibleSvgHitsAndTracksHover() throws {
        let session = ExactApp.shared.makeSession(label: "svg-ios-overflow")
        defer { session.destroy() }
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 200))
        window.rootViewController = UIViewController()
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        let overflowScene: [String: Any] = ["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 11, "n": 11, "hv": 1, "p": rect(90, 10, 30, 80)]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "svg", "style": ["overflow_x": "visible", "overflow_y": "visible"]],
            ["op": "svg", "id": 2, "scene": overflowScene],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
        ]))
        let rootView = try XCTUnwrap(p.views[1])
        let svgView = try XCTUnwrap(p.views[2])
        let outHitPt = CGPoint(x: 110, y: 50)
        let outMissPt = CGPoint(x: 130, y: 50)

        XCTAssertTrue(window.hitTest(outHitPt, with: nil) === svgView, "unclipped SVG claims hit at x=110")
        XCTAssertTrue(svgView.point(inside: outHitPt, with: nil), "unclipped SVG point(inside:) includes painted extent")
        XCTAssertTrue(window.hitTest(outMissPt, with: nil) === rootView, "empty space past painted rect misses SVG")
        XCTAssertFalse(svgView.point(inside: outMissPt, with: nil))

        var log: [String] = []
        p.onHover = { id, over in log.append("\(id)\(over ? "+" : "-")") }
        let g = FakeHover()
        g.phase = .began; g.point = outHitPt
        svgView.hovering(g)
        XCTAssertEqual(log, ["11+"])
        XCTAssertEqual(p.hoverTrack.point, outHitPt)
        XCTAssertTrue(p.hoverTrack.target === svgView)
        // Reconcile on a resting pointer over the overflowing rect keeps it hovered.
        p.apply(wireBatch([["op": "svg", "id": 2, "scene": overflowScene]]))
        XCTAssertEqual(log, ["11+"])
        g.phase = .ended; g.point = outMissPt
        svgView.hovering(g)
        XCTAssertEqual(log, ["11+", "11-"])

        // Agent `hover at` accepts out-of-box points hitting an unclipped SVG shape.
        log.removeAll()
        let agent = Agent(session: session)
        let rOut = agent.tap(["id": 2, "hover": true, "at": [110.0, 50.0]])
        XCTAssertNil(rOut["error"], "\(rOut)")
        XCTAssertEqual(log, ["11+"])

        // Clipped `overflow="hidden"` SVG rejects out-of-box hits, `point(inside:)`, and agent `at`.
        p.apply(wireBatch([
            ["op": "style", "id": 2, "style": ["overflow_x": "hidden", "overflow_y": "hidden"]],
            ["op": "svg", "id": 2, "scene": ["box": [0, 0, 100, 100], "clip": 1, "t": identity, "els": [
                shape(["id": 11, "n": 11, "hv": 1, "p": rect(90, 10, 30, 80)]),
            ]]],
        ]))
        XCTAssertTrue(window.hitTest(outHitPt, with: nil) === rootView, "clipped SVG refuses hit at x=110")
        XCTAssertFalse(svgView.point(inside: outHitPt, with: nil))
        let rClipped = agent.tap(["id": 2, "hover": true, "at": [110.0, 50.0]])
        XCTAssertNotNil(rClipped["error"], "clipped SVG refuses out-of-box agent hover at [110, 50]")
    }
    #endif
}
