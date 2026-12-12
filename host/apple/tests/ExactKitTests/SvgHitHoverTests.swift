import QuartzCore
import XCTest
@testable import ExactCore
@testable import ExactKit
@testable import ExactSvg
#if os(macOS)
import AppKit
#else
import UIKit
#endif

extension SvgHitTests {
    func testSvgSceneHasShapeCursorIncludesHitTestableOverflow() {
        let host = CALayer(), svg = SvgScene()
        host.addSublayer(svg.root)
        // Unclipped overflow inheriting root cursor="pointer" exceeds AppKit's bounds cursor rect.
        svg.apply(["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 1, "n": 1, "p": rect(80, 10, 60, 80), "cu": "pointer"]),
        ]], dark: false, clock: nil)
        XCTAssertTrue(svg.hasShapeCursor(rootCursor: "pointer"))
        XCTAssertTrue(svg.hasShapeCursor(rootCursor: "auto"))
        // Clipped scene stays inside bounds, so root cursor rect suffices.
        svg.apply(["box": [0, 0, 100, 100], "clip": 1, "t": identity, "els": [
            shape(["id": 1, "n": 1, "p": rect(80, 10, 60, 80), "cu": "pointer"]),
        ]], dark: false, clock: nil)
        XCTAssertFalse(svg.hasShapeCursor(rootCursor: "pointer"))
        // Unclipped in-bounds shape matching root cursor needs no dynamic tracking.
        svg.apply(["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 1, "n": 1, "p": rect(10, 10, 40, 40), "cu": "pointer"]),
        ]], dark: false, clock: nil)
        XCTAssertFalse(svg.hasShapeCursor(rootCursor: "pointer"))
        // Non-hit-testable (`pointer-events: none`) overflowing shape does not trigger dynamic cursor tracking.
        svg.apply(["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 1, "n": 1, "p": rect(80, 10, 60, 80), "cu": "pointer", "pn": 1]),
        ]], dark: false, clock: nil)
        XCTAssertFalse(svg.hasShapeCursor(rootCursor: "pointer"))

        // Animated rect moving from inside bounds [10..30] into visible overflow [110..130] inheriting
        // root cursor="pointer" must enable dynamic cursor resolution and expand paintedBounds.
        let start = CACurrentMediaTime() - ExactEnv.t0
        let overflowAnim: [String: Any] = [
            "o": [0, 0], "i": identity, "m": identity,
            "a": [[
                "id": "slide-out", "k": "transform.translation.x", "v": [0.0, 120.0], "t": [0.0, 1.0],
                "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
            ]],
        ]
        let inBoundsAnim: [String: Any] = [
            "o": [0, 0], "i": identity, "m": identity,
            "a": [[
                "id": "slide-in", "k": "transform.translation.x", "v": [0.0, 20.0], "t": [0.0, 1.0],
                "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
            ]],
        ]
        svg.apply(["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 2, "n": 2, "p": rect(10, 10, 20, 20), "cu": "pointer", "tf": overflowAnim]),
        ]], dark: false, clock: nil)
        XCTAssertTrue(svg.hasShapeCursor(rootCursor: "pointer"), "animated overflow inheriting root cursor must resolve cursor dynamically")
        let animBounds = svg.paintedBounds()
        XCTAssertNotNil(animBounds)
        XCTAssertGreaterThan(animBounds?.maxX ?? 0, 100, "animated overflow must expand paintedBounds")
        // Same animation kept inside bounds needs no dynamic cursor.
        svg.apply(["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 2, "n": 2, "p": rect(10, 10, 20, 20), "cu": "pointer", "tf": inBoundsAnim]),
        ]], dark: false, clock: nil)
        XCTAssertFalse(svg.hasShapeCursor(rootCursor: "pointer"), "in-bounds animation matching root cursor needs no dynamic tracking")
        // Decorative (`pointer-events: none`) animated overflow does not trigger dynamic cursor.
        svg.apply(["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 2, "n": 2, "p": rect(10, 10, 20, 20), "cu": "pointer", "pn": 1, "tf": overflowAnim]),
        ]], dark: false, clock: nil)
        XCTAssertFalse(svg.hasShapeCursor(rootCursor: "pointer"))
        svg.reset()
    }

    func testSimpleSvgFirstUpdateComputesOverflowPaintedBounds() throws {
        // First compact `applySimple` update must compute `paintedBounds()` after attaching layers.
        let host = CALayer(), svg = SvgScene()
        host.addSublayer(svg.root)
        let shape = SimpleSvgShape(
            uid: 1, node: 1, digest: 7, opacity: 1, position: .zero,
            fill: .fixed(255, 0, 0, 255), stroke: .none, lineWidth: 0, lineCap: 0,
            lineJoin: 0, miterLimit: 4, evenOdd: false, passes: false, pressable: false,
            hoverable: true, hitFill: true, hitStroke: false, hitBounds: false, segOffset: 0, segCount: 5
        )
        var segs = Data()
        func appendF32(_ v: Float) { var le = v.bitPattern.littleEndian; segs.append(Data(bytes: &le, count: 4)) }
        segs.append(0); appendF32(80); appendF32(10)
        segs.append(1); appendF32(140); appendF32(10)
        segs.append(1); appendF32(140); appendF32(90)
        segs.append(1); appendF32(80); appendF32(90)
        segs.append(3)
        let simple = SimpleSvgScene(box: CGRect(x: 0, y: 0, width: 100, height: 100), clip: false,
                                    view: .identity, shapes: [shape], payload: segs)
        svg.applySimple(simple, dark: false)
        XCTAssertTrue(svg.hits(at: CGPoint(x: 110, y: 50)))
        let bounds = try XCTUnwrap(svg.paintedBounds(), "first compact SVG update must return non-nil paintedBounds")
        XCTAssertEqual(bounds.minX, 80, accuracy: 0.5)
        XCTAssertEqual(bounds.maxX, 140, accuracy: 0.5)
        XCTAssertEqual(bounds.minY, 10, accuracy: 0.5)
        XCTAssertEqual(bounds.maxY, 90, accuracy: 0.5)
        svg.reset()
    }

    func testSvgSceneHasActiveHitAnimationBoundsTransformReach() throws {
        let host = CALayer(), svg = SvgScene()
        host.addSublayer(svg.root)
        let start = CACurrentMediaTime() - ExactEnv.t0

        // 1. 5x5 shape translating between x=0 and x=20 inside a 200x100 chart:
        // reachable x=[0..25], y=[10..15]; resting pointer at x=180 must not request frames.
        let translateAnim: [String: Any] = [
            "o": [0, 0], "i": identity, "m": identity,
            "a": [[
                "id": "slide", "k": "transform.translation.x", "v": [0.0, 20.0], "t": [0.0, 1.0],
                "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
            ]],
        ]
        svg.apply(["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 1, "n": 1, "hv": 1, "p": rect(0, 10, 5, 5), "tf": translateAnim]),
        ]], dark: false, clock: nil)
        XCTAssertTrue(svg.hasActiveHitAnimation(at: CGPoint(x: 15, y: 12)), "pointer inside [0..25] translation reach must follow")
        XCTAssertFalse(svg.hasActiveHitAnimation(at: CGPoint(x: 180, y: 12)), "pointer far outside [0..25] translation reach must not spin")
        XCTAssertFalse(svg.hasActiveHitAnimation(at: CGPoint(x: 15, y: 80)), "pointer outside vertical span must not spin")

        // 2. Full rotation around (16, 16) for 16x16 shape [8..24, 8..24]: max radius is sqrt(128) ≈ 11.31.
        let spinAnim: [String: Any] = [
            "o": [16, 16], "i": identity, "m": identity,
            "a": [[
                "id": "spin", "k": "transform.rotation.z", "v": [0.0, 6.2831853], "t": [0.0, 1.0],
                "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
            ]],
        ]
        svg.apply(["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 2, "n": 2, "hv": 1, "p": rect(8, 8, 16, 16), "tf": spinAnim]),
        ]], dark: false, clock: nil)
        XCTAssertTrue(svg.hasActiveHitAnimation(at: CGPoint(x: 26, y: 16)), "pointer inside swept rotation radius must follow")
        XCTAssertFalse(svg.hasActiveHitAnimation(at: CGPoint(x: 180, y: 16)), "pointer outside rotation reach must not spin")

        // 3. Scale animation around (15, 15) from 1x to 3x on 10x10 shape [10..20]: reaches [0..30, 0..30].
        let scaleAnim: [String: Any] = [
            "o": [15, 15], "i": identity, "m": identity,
            "a": [
                ["id": "sx", "k": "transform.scale.x", "v": [1.0, 3.0], "t": [0.0, 1.0], "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0],
                ["id": "sy", "k": "transform.scale.y", "v": [1.0, 3.0], "t": [0.0, 1.0], "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0],
            ],
        ]
        svg.apply(["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 3, "n": 3, "hv": 1, "p": rect(10, 10, 10, 10), "tf": scaleAnim]),
        ]], dark: false, clock: nil)
        XCTAssertTrue(svg.hasActiveHitAnimation(at: CGPoint(x: 28, y: 15)), "pointer inside scaled reach must follow")
        XCTAssertFalse(svg.hasActiveHitAnimation(at: CGPoint(x: 180, y: 15)), "pointer outside scaled reach must not spin")

        // 4. Overshooting cubic-bezier (`y1 = 1.8`) widens translation reach beyond [0..25] without going unbounded.
        let overshootAnim: [String: Any] = [
            "o": [0, 0], "i": identity, "m": identity,
            "a": [[
                "id": "over", "k": "transform.translation.x", "v": [0.0, 20.0], "t": [0.0, 1.0],
                "c": [[0.34, 1.8, 0.64, 1.0]], "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
            ]],
        ]
        svg.apply(["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 4, "n": 4, "hv": 1, "p": rect(0, 10, 5, 5), "tf": overshootAnim]),
        ]], dark: false, clock: nil)
        XCTAssertTrue(svg.hasActiveHitAnimation(at: CGPoint(x: 30, y: 12)), "overshooting cubic-bezier must still include peak reach")
        XCTAssertFalse(svg.hasActiveHitAnimation(at: CGPoint(x: 180, y: 12)), "pointer far past overshoot must not spin")

        // 5. Two disjoint indefinitely animating shapes near x=5 and x=200 must NOT merge across the empty gap at x=100.
        let smallSlide: [String: Any] = [
            "o": [0, 0], "i": identity, "m": identity,
            "a": [[
                "id": "jiggle", "k": "transform.translation.x", "v": [0.0, 5.0], "t": [0.0, 1.0],
                "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
            ]],
        ]
        svg.apply(["box": [0, 0, 240, 100], "t": identity, "els": [
            shape(["id": 10, "n": 10, "hv": 1, "p": rect(5, 10, 10, 10), "tf": smallSlide]),
            shape(["id": 11, "n": 11, "hv": 1, "p": rect(200, 10, 10, 10), "tf": smallSlide]),
        ]], dark: false, clock: nil)
        XCTAssertTrue(svg.hasActiveHitAnimation(at: CGPoint(x: 10, y: 15)))
        XCTAssertTrue(svg.hasActiveHitAnimation(at: CGPoint(x: 205, y: 15)))
        XCTAssertFalse(svg.hasActiveHitAnimation(at: CGPoint(x: 100, y: 15)), "empty gap between disjoint animated shapes must not wake frame clock")

        // 5b. One animating `<g>` translating dx=0..10 containing two disjoint shapes at x=5 and x=200 also leaves x=100 quiet.
        let groupSlide: [String: Any] = [
            "id": 12, "n": 12, "g": 1, "o": 1.0,
            "tf": [
                "o": [0, 0], "i": identity, "m": identity,
                "a": [[
                    "id": "gslide", "k": "transform.translation.x", "v": [0.0, 10.0], "t": [0.0, 1.0],
                    "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
                ]],
            ],
            "c": [
                shape(["id": 13, "n": 13, "hv": 1, "p": rect(5, 10, 10, 10)]),
                shape(["id": 14, "n": 14, "hv": 1, "p": rect(200, 10, 10, 10)]),
            ],
        ]
        svg.apply(["box": [0, 0, 240, 100], "t": identity, "els": [groupSlide]], dark: false, clock: nil)
        XCTAssertTrue(svg.hasActiveHitAnimation(at: CGPoint(x: 15, y: 15)))
        XCTAssertTrue(svg.hasActiveHitAnimation(at: CGPoint(x: 210, y: 15)))
        XCTAssertFalse(svg.hasActiveHitAnimation(at: CGPoint(x: 100, y: 15)), "empty gap between disjoint shapes inside one animating group must not wake frame clock")

        // 6. Static clip-path excludes points outside the clip even when an animated shape moves through them.
        let wideSlide: [String: Any] = [
            "o": [0, 0], "i": identity, "m": identity,
            "a": [[
                "id": "wide", "k": "transform.translation.x", "v": [0.0, 120.0], "t": [0.0, 1.0],
                "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
            ]],
        ]
        let clippedGroup: [String: Any] = [
            "id": 20, "n": 20, "g": 1, "o": 1.0,
            "cl": ["s": [[rect(0, 0, 40, 40), 0]]],
            "c": [shape(["id": 21, "n": 21, "hv": 1, "p": rect(5, 10, 15, 15), "tf": wideSlide])],
        ]
        svg.apply(["box": [0, 0, 200, 100], "t": identity, "els": [clippedGroup]], dark: false, clock: nil)
        XCTAssertTrue(svg.hasActiveHitAnimation(at: CGPoint(x: 20, y: 15)), "point inside static ancestor clip-path must follow")
        XCTAssertFalse(svg.hasActiveHitAnimation(at: CGPoint(x: 80, y: 15)), "point excluded by static ancestor clip-path must not wake frame clock")

        // Static clip-path directly on an animating shape that completely excludes the shape never wakes.
        svg.apply(["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 22, "n": 22, "hv": 1, "p": rect(5, 10, 15, 15),
                   "cl": ["s": [[rect(150, 10, 15, 15), 0]]], "tf": wideSlide]),
        ]], dark: false, clock: nil)
        XCTAssertFalse(svg.hasActiveHitAnimation(at: CGPoint(x: 50, y: 15)), "shape completely excluded by its own static clip-path must not wake frame clock")

        // 7 & 8 require a live window so Core Animation materializes `presentation()` layers.
        #if os(macOS)
        _ = NSApplication.shared
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 240, height: 120),
                           styleMask: [.titled], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        let view = NSView(frame: NSRect(x: 0, y: 0, width: 240, height: 120))
        view.wantsLayer = true
        win.contentView = view
        win.orderFrontRegardless()
        defer { win.orderOut(nil); win.close() }
        let liveHost = try XCTUnwrap(view.layer)
        #else
        let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 240, height: 120))
        win.rootViewController = UIViewController()
        win.makeKeyAndVisible()
        defer { win.isHidden = true }
        let liveHost = try XCTUnwrap(win.rootViewController?.view.layer)
        #endif
        let liveSvg = SvgScene()
        liveHost.addSublayer(liveSvg.root)
        defer { liveSvg.reset(); liveSvg.root.removeFromSuperlayer() }

        // 7. Completed forwards-filled transform on ancestor `<g>` (`activeHitAnimations == []`, `hasHitAnimation == true`,
        // presentation at x=100 while model is at x=0) with an actively animating child shape at local [0..20, 0..20].
        let breatheAnim: [[String: Any]] = [[
            "id": "breathe", "k": "r",
            "v": [rect(0, 0, 20, 20), rect(2, 2, 16, 16)],
            "t": [0.0, 1.0], "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
        ]]
        let forwardsGroup: [String: Any] = [
            "id": 30, "n": 30, "g": 1, "o": 1.0,
            "tf": [
                "o": [0, 0], "i": identity, "m": identity,
                "a": [[
                    "id": "done-shift", "k": "transform.translation.x", "v": [0.0, 100.0], "t": [0.0, 1.0],
                    "d": 0.1, "n": 1.0, "fill": 3, "s": start - 5.0, "dl": 0.0,
                ]],
            ],
            "c": [shape(["id": 31, "n": 31, "hv": 1, "p": rect(0, 0, 20, 20), "a": breatheAnim])],
        ]
        liveSvg.apply(["box": [0, 0, 200, 100], "t": identity, "els": [forwardsGroup]], dark: false, clock: nil)
        CATransaction.flush()
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
        XCTAssertTrue(liveSvg.hasActiveHitAnimation(at: CGPoint(x: 110, y: 10)), "child animation inside forwards-filled translated group must match presented x=[100..120]")
        XCTAssertFalse(liveSvg.hasActiveHitAnimation(at: CGPoint(x: 10, y: 10)), "model x=[0..20] must not wake when forwards-filled group sits at x=100")

        // 8. Completed forwards-filled scale(2) combined with an active translation [0..20] on the same layer:
        // local [0..20] scaled 2x is [0..40], translated [0..20] reaches [0..60] (past unscaled model reach [0..40]).
        let combinedTf: [String: Any] = [
            "o": [0, 0], "i": identity, "m": identity,
            "a": [
                ["id": "done-scale", "k": "transform.scale.x", "v": [1.0, 2.0], "t": [0.0, 1.0],
                 "d": 0.1, "n": 1.0, "fill": 3, "s": start - 5.0, "dl": 0.0],
                ["id": "live-tx", "k": "transform.translation.x", "v": [0.0, 20.0], "t": [0.0, 1.0],
                 "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0],
            ],
        ]
        liveSvg.apply(["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 32, "n": 32, "hv": 1, "p": rect(0, 0, 20, 20), "tf": combinedTf]),
        ]], dark: false, clock: nil)
        CATransaction.flush()
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
        XCTAssertTrue(liveSvg.hasActiveHitAnimation(at: CGPoint(x: 50, y: 10)), "forwards-filled scale(2) + active translate(0..20) must reach x=50")
        XCTAssertFalse(liveSvg.hasActiveHitAnimation(at: CGPoint(x: 150, y: 10)), "pointer outside [0..60] combined reach must not wake")

        // 9. One-hour delayed animation: NOT active now; returns `.wake(after:)` only inside its reachable path.
        let delayedTf: [String: Any] = [
            "o": [0, 0], "i": identity, "m": identity,
            "a": [[
                "id": "hour-delay", "k": "transform.translation.x", "v": [0.0, 100.0], "t": [0.0, 1.0],
                "d": 10.0, "n": 1.0, "fill": 3, "s": start, "dl": 3600.0,
            ]],
        ]
        liveSvg.apply(["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 33, "n": 33, "hv": 1, "p": rect(0, 10, 50, 50), "tf": delayedTf]),
        ]], dark: false, clock: nil)
        XCTAssertFalse(liveSvg.hasActiveHitAnimation(at: CGPoint(x: 80, y: 35)), "delayed animation must not report active during its delay")
        if case .wake(let delay) = liveSvg.hitAnimationWatch(at: CGPoint(x: 80, y: 35)) {
            XCTAssertGreaterThan(delay, 3500, "wake must target the delayed animation's start")
        } else {
            XCTFail("expected .wake(after:) inside delayed animation's reach, got \(liveSvg.hitAnimationWatch(at: CGPoint(x: 80, y: 35)))")
        }
        XCTAssertEqual(liveSvg.hitAnimationWatch(at: CGPoint(x: 180, y: 35)), .idle, "outside delayed reach must stay idle")

        // 10. Finished `fillMode = .removed` animation clears `hasHitAnimation`, so a synchronous `.svg`
        // geometry update hits the fresh model path before `CATransaction.flush()` instead of stale `presentation()`.
        let finishedRemoved: [String: Any] = [
            "o": [0, 0], "i": identity, "m": identity,
            "a": [[
                "id": "done-removed", "k": "transform.translation.x", "v": [0.0, 100.0], "t": [0.0, 1.0],
                "d": 0.05, "n": 1.0, "fill": 0, "s": start - 5.0, "dl": 0.0,
            ]],
        ]
        liveSvg.apply(["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 34, "n": 34, "hv": 1, "p": rect(10, 10, 20, 20), "tf": finishedRemoved]),
        ]], dark: false, clock: nil)
        CATransaction.flush()
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
        // Now move the shape's model path to [60..80, 10..30] synchronously WITHOUT flushing Core Animation.
        liveSvg.apply(["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 34, "n": 34, "hv": 1, "p": rect(60, 10, 20, 20), "tf": finishedRemoved]),
        ]], dark: false, clock: nil)
        XCTAssertEqual(liveSvg.pointerHit(at: CGPoint(x: 70, y: 20)).hover, [34], "finished fillMode=.removed animation must hit fresh model geometry before flush")
        XCTAssertEqual(liveSvg.pointerHit(at: CGPoint(x: 20, y: 20)).hover, [], "finished fillMode=.removed animation must not hit stale pre-flush presentation geometry")
        svg.reset()
    }

    #if os(macOS)
    func testMacOverflowRootCursorModelTrackingSyncAndAgent() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "svg-mac-r6-cursor")
        defer { session.destroy() }
        let p = session.presenter
        let window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 260, height: 160),
                               styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        window.orderFrontRegardless()
        defer { window.orderOut(nil); window.close(); NSCursor.arrow.set() }

        // 1. After CA commits an in-bounds `overflow="visible"` SVG (`presentation() != nil`),
        // growing a shape past `bounds` expands its tracking rect synchronously (model layer tree),
        // and shrinking it back returns to `.inVisibleRect` immediately.
        let inBoundsScene: [String: Any] = ["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 11, "n": 11, "hv": 1, "p": rect(10, 10, 40, 40), "cu": "pointer"]),
        ]]
        let overflowScene: [String: Any] = ["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 11, "n": 11, "hv": 1, "p": rect(80, 10, 60, 80), "cu": "pointer"]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "svg",
             "style": ["overflow_x": "visible", "overflow_y": "visible", "cursor": "pointer"]],
            ["op": "svg", "id": 2, "scene": inBoundsScene],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 260.0, "h": 160.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
        ]))
        p.viewport.layoutSubtreeIfNeeded()
        CATransaction.flush()
        let svgView = try XCTUnwrap(p.views[2])
        XCTAssertFalse(svgView.hasSvgShapeCursor, "in-bounds shape matching root cursor uses root cursor rect")
        XCTAssertTrue(svgView.trackingAreas.contains { $0.options.contains(.inVisibleRect) })

        // Update scene to overflow WITHOUT flushing Core Animation first.
        p.apply(wireBatch([["op": "svg", "id": 2, "scene": overflowScene]]))
        XCTAssertTrue(svgView.hasSvgShapeCursor, "overflowing hit-testable shape inheriting root cursor needs dynamic cursor")
        XCTAssertTrue(
            svgView.trackingAreas.contains {
                !$0.options.contains(.inVisibleRect) && $0.options.contains(.cursorUpdate)
                    && $0.rect.contains(NSPoint(x: 110, y: 50))
            },
            "expanding a shape past bounds must grow the tracking rect synchronously without waiting for CA flush"
        )

        // 2. Hovering the overflowing portion (including the half-open right edge x == 100) shows `.pointingHand`;
        // moving off into empty space restores `.arrow`.
        let moveEdge = NSEvent.mouseEvent(with: .mouseMoved, location: svgView.convert(NSPoint(x: 100, y: 50), to: nil),
            modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 0, pressure: 0)!
        p.trackPointer(moveEdge)
        XCTAssertEqual(p.hoveredSvg, [11], "right edge x == box.maxX must not be a dead seam")
        XCTAssertEqual(p.svgCursorName, "pointer")
        XCTAssertTrue(NSCursor.current === NSCursor.pointingHand, "right edge of overflowing rect must keep pointingHand")

        let moveOverflow = NSEvent.mouseEvent(with: .mouseMoved, location: svgView.convert(NSPoint(x: 110, y: 50), to: nil),
            modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 0, pressure: 0)!
        p.trackPointer(moveOverflow)
        XCTAssertEqual(p.svgCursorName, "pointer")
        XCTAssertTrue(NSCursor.current === NSCursor.pointingHand, "overflowing rect inheriting root cursor must show pointingHand")

        let moveMiss = NSEvent.mouseEvent(with: .mouseMoved, location: svgView.convert(NSPoint(x: 110, y: 95), to: nil),
            modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 0, pressure: 0)!
        p.trackPointer(moveMiss)
        XCTAssertNil(p.svgCursorName)
        XCTAssertTrue(NSCursor.current === NSCursor.arrow)

        // 3. Agent `hover at` accepts overflowing shape hits (including x == 100) and refuses misses and clipped SVGs.
        var log: [String] = []
        p.onHover = { id, over in log.append("\(id)\(over ? "+" : "-")") }
        let agent = Agent(session: session)
        let rEdge = agent.tap(["id": 2, "hover": true, "at": [100.0, 50.0]])
        XCTAssertNil(rEdge["error"], "right edge x == box.maxX must be accepted: \(rEdge)")
        XCTAssertEqual(log, ["11+"])
        let rHit = agent.tap(["id": 2, "hover": true, "at": [110.0, 50.0]])
        XCTAssertNil(rHit["error"], "\(rHit)")
        XCTAssertEqual(log, ["11+"])
        let rMiss = agent.tap(["id": 2, "hover": true, "at": [110.0, 95.0]])
        XCTAssertNotNil(rMiss["error"], "empty space outside SVG box must be refused")

        // Vertical bottom edge y == box.maxY must also hit seamlessly.
        let verticalOverflow: [String: Any] = ["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 11, "n": 11, "hv": 1, "p": rect(10, 80, 80, 60), "cu": "pointer"]),
        ]]
        p.apply(wireBatch([["op": "svg", "id": 2, "scene": verticalOverflow]]))
        let rBottom = agent.tap(["id": 2, "hover": true, "at": [50.0, 100.0]])
        XCTAssertNil(rBottom["error"], "bottom edge y == box.maxY must be accepted: \(rBottom)")

        // Flush then shrink back in bounds WITHOUT flushing: tracking area immediately returns to `.inVisibleRect`.
        CATransaction.flush()
        p.apply(wireBatch([["op": "svg", "id": 2, "scene": inBoundsScene]]))
        XCTAssertFalse(svgView.hasSvgShapeCursor)
        XCTAssertTrue(svgView.trackingAreas.contains { $0.options.contains(.inVisibleRect) })

        // Clipped `overflow="hidden"` refuses agent out-of-box hover.
        p.apply(wireBatch([
            ["op": "style", "id": 2, "style": ["overflow_x": "hidden", "overflow_y": "hidden", "cursor": "pointer"]],
            ["op": "svg", "id": 2, "scene": overflowScene.merging(["clip": 1]) { _, new in new }],
        ]))
        XCTAssertNotNil(agent.tap(["id": 2, "hover": true, "at": [110.0, 50.0]])["error"])

        // 4. Animated rect whose model lies inside bounds [10..30] but whose forwards-filled or paused
        // presentation sits in visible overflow [110..130] inherits root `cursor="pointer"` dynamically
        // AND installs an expanded tracking area synchronously before `CATransaction.flush()`.
        let start = CACurrentMediaTime() - ExactEnv.t0
        let animOverflowScene: [String: Any] = ["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 12, "n": 12, "p": rect(10, 10, 20, 20), "cu": "pointer",
                   "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                       "id": "to-overflow", "k": "transform.translation.x", "v": [0.0, 100.0], "t": [0.0, 1.0],
                       "d": 0.05, "n": 1.0, "fill": 3, "s": start - 5.0, "dl": 0.0,
                   ]]]]),
        ]]
        p.apply(wireBatch([
            ["op": "style", "id": 2, "style": ["overflow_x": "visible", "overflow_y": "visible", "cursor": "pointer"]],
            ["op": "svg", "id": 2, "scene": animOverflowScene],
        ]))
        XCTAssertTrue(svgView.hasSvgShapeCursor, "forwards-filled animated overflow must mark hasSvgShapeCursor true before flush")
        XCTAssertTrue(
            svgView.trackingAreas.contains { !$0.options.contains(.inVisibleRect) && $0.rect.maxX >= 129 },
            "forwards-filled animated overflow must install expanded tracking rect synchronously before flush: \(svgView.trackingAreas.map(\.rect))"
        )
        CATransaction.flush()
        p.setAgentPointer(nil)
        let moveAnimOverflow = NSEvent.mouseEvent(with: .mouseMoved, location: svgView.convert(NSPoint(x: 120, y: 20), to: nil),
            modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 0, pressure: 0)!
        p.trackPointer(moveAnimOverflow)
        XCTAssertEqual(p.svgCursorName, "pointer")
        XCTAssertTrue(NSCursor.current === NSCursor.pointingHand, "presented animated overflow inheriting root cursor must show pointingHand")

        // Paused (`speed == 0` via `"h"`) animated overflow must likewise set `hasSvgShapeCursor` and tracking rect before flush.
        p.apply(wireBatch([["op": "svg", "id": 2, "scene": inBoundsScene]]))
        CATransaction.flush()
        let pausedOverflowScene: [String: Any] = ["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 13, "n": 13, "p": rect(10, 10, 20, 20), "cu": "pointer",
                   "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                       "id": "paused-overflow", "k": "transform.translation.x", "v": [0.0, 100.0], "t": [0.0, 1.0],
                       "d": 1.0, "n": 1.0, "fill": 3, "s": start, "dl": 0.0, "h": 1.0,
                   ]]]]),
        ]]
        p.apply(wireBatch([["op": "svg", "id": 2, "scene": pausedOverflowScene]]))
        XCTAssertTrue(svgView.hasSvgShapeCursor, "paused animated overflow must mark hasSvgShapeCursor true before flush")
        XCTAssertTrue(
            svgView.trackingAreas.contains { !$0.options.contains(.inVisibleRect) && $0.rect.maxX >= 129 },
            "paused animated overflow must install expanded tracking rect synchronously before flush: \(svgView.trackingAreas.map(\.rect))"
        )
    }

    func testMacTransformedAgentPointsAndInlineIdTypes() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "svg-mac-r8-transform-agent")
        defer { session.destroy() }
        let p = session.presenter
        let window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 560, height: 340),
                               styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        window.orderFrontRegardless()
        defer { window.orderOut(nil); window.close(); NSCursor.arrow.set() }

        let overflowScene: [String: Any] = ["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 61, "n": 61, "hv": 1, "p": rect(80, 10, 60, 80)]),
        ]]
        let translatedScene: [String: Any] = ["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 62, "n": 62, "hv": 1, "p": rect(80, 10, 60, 80)]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "svg", "style": ["overflow_x": "visible", "overflow_y": "visible"]],
            ["op": "create", "id": 3, "kind": "svg", "style": ["overflow_x": "visible", "overflow_y": "visible"]],
            ["op": "create", "id": 4, "kind": "view", "handlers": ["hover"]],
            ["op": "create", "id": 5, "kind": "text"],
            ["op": "svg", "id": 2, "scene": overflowScene],
            ["op": "svg", "id": 3, "scene": translatedScene],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 560.0, "h": 340.0],
            // 100x100 SVG at (60, 60) scaled 2x -> displayed box (10, 10, 200, 200); at [220, 100] maps to local (110, 50).
            ["op": "frame", "id": 2, "x": 60.0, "y": 60.0, "w": 100.0, "h": 100.0],
            ["op": "present", "id": 2, "property": "scale", "x": 2.0, "y": 2.0],
            // 100x100 SVG at (0, 220) translated +150px horizontally -> displayed box (150, 220, 100, 100); at [110, 50] hits overflow.
            ["op": "frame", "id": 3, "x": 0.0, "y": 220.0, "w": 100.0, "h": 100.0],
            ["op": "present", "id": 3, "property": "translate", "x": 150.0, "y": 0.0, "w": 0.0, "h": 0.0],
            // Non-SVG 100x100 view at (360, 60) scaled 2x -> displayed box (310, 10, 200, 200); at [150, 100] is inside visual box.
            ["op": "frame", "id": 4, "x": 360.0, "y": 60.0, "w": 100.0, "h": 100.0],
            ["op": "present", "id": 4, "property": "scale", "x": 2.0, "y": 2.0],
            ["op": "frame", "id": 5, "x": 10.0, "y": 280.0, "w": 300.0, "h": 30.0],
        ]))
        var runStyle = InlineStyle()
        try runStyle.set("font_size", .number(16))
        p.applyParagraph(5, [
            InlineText(id: 30, parent: 5, props: ["text": "Leading plain prefix text before link "], style: runStyle, handlers: [], paints: true),
            InlineText(id: 31, parent: 5, props: ["text": "Go"], style: runStyle, handlers: ["hover"], paints: true),
        ])
        p.viewport.layoutSubtreeIfNeeded()
        CATransaction.flush()

        var log: [String] = []
        p.onHover = { id, over in log.append("\(id)\(over ? "+" : "-")") }
        let agent = Agent(session: session)

        // (a) Scaled overflow SVG accepts displayed-box offset [220, 100] and rejects miss [220, 190].
        let hitScaled = agent.tap(["id": 2, "hover": true, "at": [220.0, 100.0]])
        XCTAssertNil(hitScaled["error"], "macOS scaled SVG overflow hit must succeed: \(hitScaled)")
        XCTAssertEqual(log, ["61+"])
        XCTAssertNotNil(agent.tap(["id": 2, "hover": true, "at": [220.0, 190.0]])["error"])

        // (b) Translated overflow SVG accepts [110, 50] through layer.transform.
        log.removeAll()
        let hitTranslated = agent.tap(["id": 3, "hover": true, "at": [110.0, 50.0]])
        XCTAssertNil(hitTranslated["error"], "macOS translated SVG overflow hit must succeed: \(hitTranslated)")
        XCTAssertEqual(log, ["61-", "62+"])

        // (c) Non-SVG CSS-scaled box accepts [150, 100] inside its 200x200 visual box and rejects [210, 100].
        log.removeAll()
        let hitBox = agent.tap(["id": 4, "hover": true, "at": [150.0, 100.0]])
        XCTAssertNil(hitBox["error"], "macOS scaled non-SVG box must accept point inside 200x200 visual box: \(hitBox)")
        XCTAssertEqual(log, ["62-", "4+"])
        XCTAssertNotNil(agent.tap(["id": 4, "hover": true, "at": [210.0, 100.0]])["error"])

        // Inline hover accepts both Swift Int and UInt32 IDs and aims at the trailing run's fragment, not paragraph center.
        log.removeAll()
        let hitInlineInt = agent.tap(["id": Int(31), "hover": true])
        XCTAssertNil(hitInlineInt["error"], "\(hitInlineInt)")
        XCTAssertEqual(hitInlineInt["tapped"] as? Int, 31)
        XCTAssertEqual(log, ["4-", "31+"])
        let hitInlineU32 = agent.tap(["id": UInt32(31), "hover": true])
        XCTAssertNil(hitInlineU32["error"], "\(hitInlineU32)")
        XCTAssertEqual(hitInlineU32["tapped"] as? Int, 31)
    }

    func testMacHitAnimationFollowSkipsDecorativeAndOutOfBoundsSvgs() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "svg-mac-r6-anim-gate")
        defer { session.destroy() }
        let p = session.presenter
        let window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 200),
                               styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        window.orderFrontRegardless()
        defer { window.orderOut(nil); window.close(); NSCursor.arrow.set() }

        let start = CACurrentMediaTime() - ExactEnv.t0
        let spinAnim: [String: Any] = [
            "o": [16, 16], "i": identity, "m": identity,
            "a": [[
                "id": "spin", "k": "transform.rotation.z", "v": [0.0, 6.2831853], "t": [0.0, 1.0],
                "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
            ]],
        ]
        let breatheAnim: [[String: Any]] = [[
            "id": "breathe", "k": "r",
            "v": [rect(22, 12, 6, 6), rect(15, 5, 20, 20)],
            "t": [0.0, 1.0], "d": 1.2, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
        ]]
        // 2: Sparkline-like non-hoverable auto-cursor `overflow="visible"` SVG with infinite `r` + `transform`.
        let sparkScene: [String: Any] = ["box": [0, 0, 50, 32], "t": identity, "els": [
            shape(["id": 11, "n": 11, "p": rect(22, 12, 6, 6), "a": breatheAnim]),
            shape(["id": 12, "n": 12, "p": rect(8, 8, 16, 16), "tf": spinAnim]),
        ]]
        // 3: Decorative `pointer-events="none"` infinitely rotating `overflow="visible"` SVG.
        let decorativeScene: [String: Any] = ["box": [0, 0, 32, 32], "t": identity, "els": [
            shape(["id": 21, "n": 21, "pn": 1, "p": rect(4, 4, 24, 24), "tf": spinAnim]),
        ]]
        // 4: Clipped hoverable SVG with infinite transform animation at x=[220..300].
        let clippedHoverScene: [String: Any] = ["box": [0, 0, 80, 80], "clip": 1, "t": identity, "els": [
            shape(["id": 31, "n": 31, "hv": 1, "p": rect(10, 10, 30, 30), "tf": spinAnim]),
        ]]
        // 5: Distant `overflow="visible"` SVG with infinite `r` animation only at x=[220..270], y=[120..152].
        let distantRingScene: [String: Any] = ["box": [0, 0, 50, 32], "t": identity, "els": [
            shape(["id": 41, "n": 41, "p": rect(22, 12, 6, 6), "a": breatheAnim]),
        ]]

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "svg", "style": ["overflow_x": "visible", "overflow_y": "visible"]],
            ["op": "create", "id": 3, "kind": "svg", "style": ["overflow_x": "visible", "overflow_y": "visible"]],
            ["op": "create", "id": 4, "kind": "svg", "style": ["overflow_x": "hidden", "overflow_y": "hidden"]],
            ["op": "create", "id": 5, "kind": "svg", "style": ["overflow_x": "visible", "overflow_y": "visible"]],
            ["op": "create", "id": 6, "kind": "view", "handlers": ["hover"]],
            ["op": "svg", "id": 2, "scene": sparkScene],
            ["op": "svg", "id": 3, "scene": decorativeScene],
            ["op": "svg", "id": 4, "scene": clippedHoverScene],
            ["op": "svg", "id": 5, "scene": distantRingScene],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 50.0, "h": 32.0],
            ["op": "frame", "id": 3, "x": 80.0, "y": 10.0, "w": 32.0, "h": 32.0],
            ["op": "frame", "id": 4, "x": 220.0, "y": 10.0, "w": 80.0, "h": 80.0],
            ["op": "frame", "id": 5, "x": 220.0, "y": 120.0, "w": 50.0, "h": 32.0],
            ["op": "frame", "id": 6, "x": 10.0, "y": 120.0, "w": 80.0, "h": 40.0],
        ]))
        p.viewport.layoutSubtreeIfNeeded()
        CATransaction.flush()
        let rootView = try XCTUnwrap(p.views[1])
        let clippedSvg = try XCTUnwrap(p.views[4])
        let hoverBox = try XCTUnwrap(p.views[6])

        // 1. Resting pointer over plain background (and over sparkline itself) must NOT start followLink.
        p.setAgentPointer(rootView.convert(NSPoint(x: 150, y: 150), to: nil), in: window)
        p.hoverUnderPointer()
        XCTAssertFalse(p.followPending, "non-hoverable infinite SVG animations and clipped out-of-bounds SVGs must not spin followLink")

        p.setAgentPointer(rootView.convert(NSPoint(x: 25, y: 25), to: nil), in: window)
        p.hoverUnderPointer()
        XCTAssertFalse(p.followPending, "resting over a sparkline-style auto-cursor SVG without hover must not spin followLink")

        // 2. Remove the non-hoverable spinning transform (`id: 2`) and rest on hoverable button `id: 6`:
        // decorative `pointer-events="none"` spinner (`id: 3`), clipped out-of-bounds SVG (`id: 4`),
        // and distant breathing ring (`id: 5`) still must NOT spin followLink even while `hoveredNodes` is non-empty!
        p.apply(wireBatch([["op": "children", "id": 1, "ids": [3, 4, 5, 6]], ["op": "destroy", "id": 2]]))
        p.setAgentPointer(hoverBox.convert(NSPoint(x: 20, y: 20), to: nil), in: window)
        p.hoverUnderPointer()
        XCTAssertEqual(p.hoveredNodes.map(\.id), [6])
        XCTAssertFalse(p.followPending, "pointer-events:none spinner, clipped SVG, and distant breathing ring must not spin followLink while hovering unrelated button")

        // 3. Moving pointer inside the clipped hoverable animated SVG DOES activate followLink
        // only when the pointer is within the animating shape's reachable bounds.
        p.setAgentPointer(clippedSvg.convert(NSPoint(x: 25, y: 25), to: nil), in: window)
        p.hoverUnderPointer()
        XCTAssertTrue(p.followPending, "resting pointer inside an animated hoverable SVG's reach must run followLink")

        // 4. Inside a 200-pt chart with a 5-pt shape translating between x=0 and x=20,
        // resting at x=180 must NOT spin followLink while resting at x=15 must.
        let smallSlide: [String: Any] = [
            "o": [0, 0], "i": identity, "m": identity,
            "a": [[
                "id": "slide5", "k": "transform.translation.x", "v": [0.0, 20.0], "t": [0.0, 1.0],
                "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
            ]],
        ]
        let chartScene: [String: Any] = ["box": [0, 0, 200, 60], "t": identity, "els": [
            shape(["id": 51, "n": 51, "hv": 1, "p": rect(0, 10, 5, 5), "tf": smallSlide]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 7, "kind": "svg"],
            ["op": "svg", "id": 7, "scene": chartScene],
            ["op": "children", "id": 1, "ids": [7]],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 200.0, "h": 60.0],
        ]))
        let chartSvg = try XCTUnwrap(p.views[7])
        p.setAgentPointer(chartSvg.convert(NSPoint(x: 180, y: 12), to: nil), in: window)
        p.hoverUnderPointer()
        XCTAssertFalse(p.followPending, "unreachable transform animation inside the same SVG must not spin followLink")
        p.setAgentPointer(chartSvg.convert(NSPoint(x: 15, y: 12), to: nil), in: window)
        p.hoverUnderPointer()
        XCTAssertTrue(p.followPending, "pointer inside the translating shape's reachable [0..25] band must run followLink")

        // 5. A 1-hour delayed hoverable animation must NOT spin followLink during its delay;
        // repeated moves inside its reach reuse one reschedulable WakeTimer, and firing the wake
        // after advancing layer time into the active interval activates followLink.
        let hourDelayScene: [String: Any] = ["box": [0, 0, 200, 60], "t": identity, "els": [
            shape(["id": 52, "n": 52, "hv": 1, "p": rect(0, 10, 20, 20),
                   "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                       "id": "hour-slide", "k": "transform.translation.x", "v": [0.0, 80.0], "t": [0.0, 1.0],
                       "d": 60.0, "n": 1.0, "fill": 3, "s": start, "dl": 3600.0,
                   ]]]]),
        ]]
        p.apply(wireBatch([["op": "svg", "id": 7, "scene": hourDelayScene]]))
        CATransaction.flush()
        let chartRoot = try XCTUnwrap(chartSvg.layer?.sublayers?.first { $0.name == SvgLink.rootName })
        p.setAgentPointer(chartSvg.convert(NSPoint(x: 50, y: 20), to: nil), in: window)
        p.hoverUnderPointer()
        XCTAssertFalse(p.followPending, "1-hour delayed animation must not spin followLink during delay")
        XCTAssertTrue(p.followWakePending, "1-hour delayed animation must schedule a wake in its reachable path")
        let timerId = try XCTUnwrap(p.followWakeTimerIdentity)
        for dx in 1...20 {
            p.setAgentPointer(chartSvg.convert(NSPoint(x: 50 + CGFloat(dx), y: 20), to: nil), in: window)
            p.hoverUnderPointer()
            XCTAssertTrue(p.followWakeTimerIdentity === timerId, "rescheduling wake must reuse one timer source")
        }
        chartRoot.timeOffset = 3600.0
        CATransaction.flush()
        p.fireFollowWake()
        XCTAssertTrue(p.followPending, "firing wake in active interval must schedule followLink")
        XCTAssertFalse(p.followWakePending)
        chartRoot.timeOffset = 0.0
        CATransaction.flush()
        p.setAgentPointer(chartSvg.convert(NSPoint(x: 180, y: 20), to: nil), in: window)
        p.hoverUnderPointer()
        XCTAssertFalse(p.followPending)
        XCTAssertFalse(p.followWakePending, "moving pointer outside delayed animation's reach must cancel wake")
    }
    #endif

    #if os(iOS)
    func testIOSRestingPointerFollowsSvgAnimationToSettledFrameAndClipsAgentOverflow() throws {
        let session = ExactApp.shared.makeSession(label: "svg-ios-r6-anim")
        defer { session.destroy() }
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 220))
        window.rootViewController = UIViewController()
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        // 1. Slice `21` translates from x=0..50 to x=100..150 on a controlled layer clock:
        // holds at x=0..50 for the first 30s (immune to setup pauses), then advances via `svgRoot.timeOffset`
        // and ticks through the registered `FrameClock.shared` callback to mid-animation and settled frames.
        let start = CACurrentMediaTime() - ExactEnv.t0
        let slideScene: [String: Any] = ["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 21, "n": 21, "hv": 1, "p": rect(0, 10, 50, 50),
                   "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                       "id": "slide", "k": "transform.translation.x", "v": [0.0, 0.0, 100.0], "t": [0.0, 0.5, 1.0],
                       "d": 60.0, "n": 1.0, "fill": 3, "s": start, "dl": 0.0,
                   ]]]]),
        ]]
        let spinAnim: [String: Any] = [
            "o": [16, 16], "i": identity, "m": identity,
            "a": [[
                "id": "spin", "k": "transform.rotation.z", "v": [0.0, 6.2831853], "t": [0.0, 1.0],
                "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
            ]],
        ]
        let decorativeScene: [String: Any] = ["box": [0, 0, 32, 32], "t": identity, "els": [
            shape(["id": 31, "n": 31, "pn": 1, "p": rect(4, 4, 24, 24), "tf": spinAnim]),
        ]]
        let clippedOutsideScene: [String: Any] = ["box": [0, 0, 60, 60], "clip": 1, "t": identity, "els": [
            shape(["id": 41, "n": 41, "hv": 1, "p": rect(10, 10, 30, 30), "tf": spinAnim]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "svg"],
            ["op": "create", "id": 3, "kind": "svg", "style": ["overflow_x": "visible", "overflow_y": "visible"]],
            ["op": "create", "id": 4, "kind": "svg", "style": ["overflow_x": "hidden", "overflow_y": "hidden"]],
            ["op": "create", "id": 5, "kind": "view", "handlers": ["hover"]],
            ["op": "svg", "id": 2, "scene": slideScene],
            ["op": "svg", "id": 3, "scene": decorativeScene],
            ["op": "svg", "id": 4, "scene": clippedOutsideScene],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 220.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ["op": "frame", "id": 3, "x": 210.0, "y": 0.0, "w": 32.0, "h": 32.0],
            ["op": "frame", "id": 4, "x": 250.0, "y": 0.0, "w": 60.0, "h": 60.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 120.0, "w": 80.0, "h": 40.0],
        ]))
        CATransaction.flush()
        let svgView = try XCTUnwrap(p.views[2])
        let svgRoot = try XCTUnwrap(svgView.layer.sublayers?.first { $0.name == SvgLink.rootName })
        let hoverBox = try XCTUnwrap(p.views[5])
        var log: [String] = []
        p.onHover = { id, over in log.append("\(id)\(over ? "+" : "-")") }

        let g = FakeHover()
        g.phase = .began; g.point = CGPoint(x: 20, y: 35)
        svgView.hovering(g)
        XCTAssertEqual(log, ["21+"])
        XCTAssertTrue(p.hoverFollowPending, "active SVG translate animation under resting pointer must request FrameClock ticks")
        let link = try XCTUnwrap(FrameClock.shared.link)

        // Advance layer clock mid-animation (slice at x~67..117, past x=20, still running):
        // firing the registered FrameClock callback must leave `21` while keeping FrameClock active.
        svgRoot.timeOffset = 50.0
        CATransaction.flush()
        FrameClock.shared.fire(link)
        XCTAssertEqual(log, ["21+", "21-"], "registered FrameClock callback must leave translated slice mid-animation")
        XCTAssertTrue(p.hoverFollowPending, "FrameClock must remain active until animation settles")

        // Advance layer clock past completion + settle grace: firing the registered callback must drop FrameClock.
        svgRoot.timeOffset = 61.0
        CATransaction.flush()
        FrameClock.shared.fire(link)
        XCTAssertEqual(log, ["21+", "21-"])
        XCTAssertFalse(p.hoverFollowPending, "registered FrameClock callback must drop FrameClock after settled frame")
        svgRoot.timeOffset = 0.0

        // 1b. A 1-hour delayed animation must NOT keep FrameClock running after commit during its delay;
        // repeated moves reuse one reschedulable WakeTimer, and firing the registered wake after advancing
        // layer time into the active interval deterministically activates FrameClock (no wall-clock race).
        let delayedStart = CACurrentMediaTime() - ExactEnv.t0
        let hourDelayScene: [String: Any] = ["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 23, "n": 23, "hv": 1, "p": rect(0, 10, 50, 50),
                   "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                       "id": "hour-delay", "k": "transform.translation.x", "v": [0.0, 100.0], "t": [0.0, 1.0],
                       "d": 60.0, "n": 1.0, "fill": 3, "s": delayedStart, "dl": 3600.0,
                   ]]]]),
        ]]
        p.apply(wireBatch([["op": "svg", "id": 2, "scene": hourDelayScene]]))
        CATransaction.flush()
        if let postLink = FrameClock.shared.link, p.hoverFollowPending { FrameClock.shared.fire(postLink) }
        g.phase = .changed; g.point = CGPoint(x: 80, y: 35)
        svgView.hovering(g)
        XCTAssertFalse(p.hoverFollowPending, "1-hour delayed animation must not spin FrameClock during delay")
        XCTAssertTrue(p.hoverWakePending, "1-hour delayed animation must schedule a wake in its translation path")
        let timerId = try XCTUnwrap(p.hoverWakeTimerIdentity)
        for dx in 1...20 {
            g.phase = .changed; g.point = CGPoint(x: 80 + CGFloat(dx), y: 35)
            svgView.hovering(g)
            XCTAssertTrue(p.hoverWakeTimerIdentity === timerId, "rescheduling wake must reuse one timer source")
        }
        svgRoot.timeOffset = 3600.0
        CATransaction.flush()
        p.fireHoverWake()
        XCTAssertTrue(p.hoverFollowPending, "firing registered wake in active interval must activate FrameClock")
        XCTAssertFalse(p.hoverWakePending)
        svgRoot.timeOffset = 0.0
        CATransaction.flush()
        g.phase = .changed; g.point = CGPoint(x: 180, y: 35)
        svgView.hovering(g)
        XCTAssertFalse(p.hoverFollowPending)
        XCTAssertFalse(p.hoverWakePending, "moving pointer outside delayed translation path must cancel wake")

        // 2. Resting on hoverable box `id: 5` while `pointer-events="none"` spinner (`id: 3`) and
        // clipped out-of-bounds animated SVG (`id: 4`) run must NOT keep FrameClock active.
        log.removeAll()
        g.phase = .began; g.point = CGPoint(x: 20, y: 20)
        hoverBox.hovering(g)
        XCTAssertEqual(log, ["5+"])
        XCTAssertFalse(p.hoverFollowPending, "decorative pointer-events:none and clipped out-of-bounds SVGs must not spin FrameClock")

        // 2b. Inside a 200-pt chart with a 5-pt shape translating x=0..20, resting at x=180 must not spin FrameClock.
        let smallSlide: [String: Any] = ["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 22, "n": 22, "hv": 1, "p": rect(0, 10, 5, 5),
                   "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                       "id": "slide5", "k": "transform.translation.x", "v": [0.0, 20.0], "t": [0.0, 1.0],
                       "d": 1.0, "n": -1.0, "fill": 0, "s": start, "dl": 0.0,
                   ]]]]),
        ]]
        p.apply(wireBatch([["op": "svg", "id": 2, "scene": smallSlide]]))
        CATransaction.flush()
        if let postLink = FrameClock.shared.link, p.hoverFollowPending { FrameClock.shared.fire(postLink) }
        g.phase = .began; g.point = CGPoint(x: 180, y: 12)
        svgView.hovering(g)
        XCTAssertFalse(p.hoverFollowPending, "unreachable transform animation inside the same iOS SVG must not spin FrameClock")
        g.phase = .changed; g.point = CGPoint(x: 15, y: 12)
        svgView.hovering(g)
        XCTAssertTrue(p.hoverFollowPending, "resting inside reachable [0..25] band must request FrameClock ticks")

        // 3. Agent `hover at` refuses overflowing SVG points cut by a clipping ancestor (`overflow="hidden"`).
        let overflowScene: [String: Any] = ["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 51, "n": 51, "hv": 1, "p": rect(80, 10, 60, 80)]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 7, "kind": "view", "style": ["overflow_x": "hidden", "overflow_y": "hidden"]],
            ["op": "create", "id": 8, "kind": "svg", "style": ["overflow_x": "visible", "overflow_y": "visible"]],
            ["op": "svg", "id": 8, "scene": overflowScene],
            ["op": "children", "id": 7, "ids": [8]],
            ["op": "children", "id": 1, "ids": [7]],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 105.0, "h": 120.0],
            ["op": "frame", "id": 8, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
        ]))
        let agent = Agent(session: session)
        XCTAssertNil(agent.tap(["id": 8, "hover": true, "at": [102.0, 50.0]])["error"], "inside parent clip succeeds")
        XCTAssertNotNil(agent.tap(["id": 8, "hover": true, "at": [115.0, 50.0]])["error"], "outside parent clip must be refused")
    }

    func testIOSScaledSvgOverflowAndInlineAgentHoverUpdateRestingPointer() throws {
        let session = ExactApp.shared.makeSession(label: "svg-ios-r7-agent")
        defer { session.destroy() }
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 320))
        window.rootViewController = UIViewController()
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        // 1. A 100x100 `overflow="visible"` SVG scaled 2x around its center (frame at (60, 60) -> displayed box
        // (10, 10, 200, 200)): rect x=[80..140], y=[10..90] is visible at offsets x=[160..280], y=[20..180]
        // from the displayed box's top-left; `at: [220, 100]` maps to local (110, 50) and must hit slice 61.
        let scaledOverflow: [String: Any] = ["box": [0, 0, 100, 100], "t": identity, "els": [
            shape(["id": 61, "n": 61, "hv": 1, "p": rect(80, 10, 60, 80)]),
        ]]
        let chartScene: [String: Any] = ["box": [0, 0, 80, 80], "t": identity, "els": [
            shape(["id": 71, "n": 71, "hv": 1, "p": rect(0, 0, 50, 50)]),
        ]]
        let updatedChartScene: [String: Any] = ["box": [0, 0, 80, 80], "t": identity, "els": [
            shape(["id": 71, "n": 71, "hv": 1, "p": rect(0, 0, 52, 50)]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "svg", "style": ["overflow_x": "visible", "overflow_y": "visible"]],
            ["op": "create", "id": 3, "kind": "svg"],
            ["op": "create", "id": 4, "kind": "text"],
            ["op": "svg", "id": 2, "scene": scaledOverflow],
            ["op": "svg", "id": 3, "scene": chartScene],
            ["op": "children", "id": 1, "ids": [2, 3, 4]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 320.0],
            ["op": "frame", "id": 2, "x": 60.0, "y": 60.0, "w": 100.0, "h": 100.0],
            ["op": "present", "id": 2, "property": "scale", "x": 2.0, "y": 2.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 220.0, "w": 80.0, "h": 80.0],
            ["op": "frame", "id": 4, "x": 100.0, "y": 220.0, "w": 160.0, "h": 40.0],
        ]))
        var runStyle = InlineStyle()
        try runStyle.set("font_size", .number(18))
        p.applyParagraph(4, [
            InlineText(id: 30, parent: 4, props: ["text": "Legend"], style: runStyle, handlers: ["hover"], paints: true),
        ])
        CATransaction.flush()

        var log: [String] = []
        p.onHover = { id, over in log.append("\(id)\(over ? "+" : "-")") }
        let agent = Agent(session: session)

        let hitScaled = agent.tap(["id": 2, "hover": true, "at": [220.0, 100.0]])
        XCTAssertNil(hitScaled["error"], "scaled SVG overflow hit at [220, 100] (local 110, 50) must succeed: \(hitScaled)")
        XCTAssertEqual(log, ["61+"])
        let missScaled = agent.tap(["id": 2, "hover": true, "at": [220.0, 190.0]])
        XCTAssertNotNil(missScaled["error"], "scaled SVG miss at [220, 190] (local 110, 95) must be refused")

        // 2. Hover chart slice 71 via agent, then hover inline legend span 30, then apply an SVG scene update:
        // resting pointer must point at legend span 30 so reconciliation keeps 30 hovered instead of jumping back to 71.
        log.removeAll()
        let hitChart = agent.tap(["id": 3, "hover": true, "at": [20.0, 20.0]])
        XCTAssertNil(hitChart["error"], "\(hitChart)")
        XCTAssertEqual(log, ["61-", "71+"])

        let hitLegend = agent.tap(["id": UInt32(30), "hover": true])
        XCTAssertNil(hitLegend["error"], "\(hitLegend)")
        XCTAssertEqual(hitLegend["tapped"] as? Int, 30)
        XCTAssertEqual(log, ["61-", "71+", "71-", "30+"])

        p.apply(wireBatch([["op": "svg", "id": 3, "scene": updatedChartScene]]))
        waitForMainQueue()
        XCTAssertEqual(p.hoveredInline, 30, "SVG update after inline agent hover must keep legend hovered")
        XCTAssertTrue(p.hoveredSvg.isEmpty, "SVG update must not jump back to the previously hovered chart slice")
        XCTAssertEqual(log, ["61-", "71+", "71-", "30+"])

        // 3. Hover chart slice 71, then toggle an overlapping plain sibling `pointer-events: none -> auto -> none`
        // AND stacking order behind -> front -> behind WITHOUT moving the pointer: saved pointer location must
        // survive layout-driven occlusion so slice 71 both leaves and re-enters without another hover event.
        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "view", "style": ["pointer_events": "none"]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 220.0, "w": 80.0, "h": 80.0],
        ]))
        log.removeAll()
        XCTAssertNil(agent.tap(["id": 3, "hover": true, "at": [20.0, 20.0]])["error"])
        XCTAssertEqual(log, ["30-", "71+"])
        p.apply(wireBatch([["op": "style", "id": 5, "style": ["pointer_events": "auto"]]]))
        XCTAssertEqual(log, ["30-", "71+", "71-"], "overlapping sibling changing pointer-events none -> auto must leave slice")
        XCTAssertTrue(p.hoveredSvg.isEmpty)
        XCTAssertNotNil(p.hoverTrack.point, "layout-driven occlusion must preserve saved pointer location")
        p.apply(wireBatch([["op": "style", "id": 5, "style": ["pointer_events": "none"]]]))
        XCTAssertEqual(log, ["30-", "71+", "71-", "71+"], "switching sibling pointer-events back auto -> none must re-enter slice without moving pointer")
        XCTAssertEqual(p.hoveredSvg, [71])

        // Raise sibling 5 (now pointer-events: auto) in front of chart 3, then lower it behind chart 3 without moving pointer.
        p.apply(wireBatch([["op": "children", "id": 1, "ids": [2, 5, 3, 4]], ["op": "style", "id": 5, "style": ["pointer_events": "auto"]]]))
        log.removeAll()
        p.apply(wireBatch([["op": "children", "id": 1, "ids": [2, 3, 5, 4]]]))
        XCTAssertEqual(log, ["71-"], "raising an overlapping sibling in stacking order must leave slice")
        p.apply(wireBatch([["op": "children", "id": 1, "ids": [2, 5, 3, 4]]]))
        XCTAssertEqual(log, ["71-", "71+"], "lowering the sibling back behind chart must re-enter slice without moving pointer")

        // 4. Pure `.present`-only fast path (`applyPresentOnly`) translating a two-slice chart 20pt right under
        // a stationary pointer at x=60 (slices meet at x=50): right slice must leave and left slice must enter.
        let twoSliceScene: [String: Any] = ["box": [0, 0, 100, 60], "t": identity, "els": [
            shape(["id": 72, "n": 72, "hv": 1, "p": rect(0, 0, 50, 60)]),
            shape(["id": 73, "n": 73, "hv": 1, "p": rect(50, 0, 50, 60)]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 6, "kind": "svg"],
            ["op": "svg", "id": 6, "scene": twoSliceScene],
            ["op": "children", "id": 1, "ids": [2, 5, 3, 4, 6]],
            ["op": "frame", "id": 6, "x": 0.0, "y": 140.0, "w": 100.0, "h": 60.0],
        ]))
        log.removeAll()
        XCTAssertNil(agent.tap(["id": 6, "hover": true, "at": [60.0, 30.0]])["error"])
        XCTAssertEqual(log, ["71-", "73+"])
        log.removeAll()
        p.apply(wireBatch([
            ["op": "present", "id": 6, "property": "translate", "x": 20.0, "y": 0.0, "w": 0.0, "h": 0.0],
        ]))
        XCTAssertEqual(log, ["73-", "72+"], "pure .present translate fast path must reconcile resting pointer from right slice to left slice")
        XCTAssertEqual(p.hoveredSvg, [72])
    }

    func testIOSNativeScrollAndPostCommitSvgAnimationsReconcileRestingHover() throws {
        let session = ExactApp.shared.makeSession(label: "svg-ios-r10-scroll-commit")
        defer { session.destroy() }
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 220))
        window.rootViewController = UIViewController()
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        // 1. Native UIScrollView scroll without a presenter batch must reconcile resting hover
        // across two slices inside one SVG view.
        let tallChart: [String: Any] = ["box": [0, 0, 200, 200], "t": identity, "els": [
            shape(["id": 11, "n": 11, "hv": 1, "p": rect(0, 0, 200, 80)]),
            shape(["id": 12, "n": 12, "hv": 1, "p": rect(0, 100, 200, 80)]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 3, "kind": "svg"],
            ["op": "svg", "id": 3, "scene": tallChart],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 220.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ["op": "content", "id": 2, "w": 200.0, "h": 200.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 200.0, "h": 200.0],
        ]))
        CATransaction.flush()
        let scrollNode = try XCTUnwrap(p.views[2])
        let sv = try XCTUnwrap(scrollNode.scrollView)
        let svgView = try XCTUnwrap(p.views[3])
        var log: [String] = []
        p.onHover = { id, over in log.append("\(id)\(over ? "+" : "-")") }

        let g = FakeHover()
        g.phase = .began; g.point = CGPoint(x: 50, y: 40)
        svgView.hovering(g)
        XCTAssertEqual(log, ["11+"])

        sv.contentOffset = CGPoint(x: 0, y: 100)
        scrollNode.scrollViewDidScroll(sv)
        waitForMainQueue()
        XCTAssertEqual(log, ["11+", "11-", "12+"], "native scroll without presenter batch must transition hover from first slice to second slice")
        XCTAssertEqual(p.hoveredSvg, [12])
        g.phase = .ended
        svgView.hovering(g)

        // 2. Post-commit one-shot FrameClock tick reconciles paused, completed forwards-filled,
        // delayed backwards-filled, and nested paused-group + active-child `.svg` batches
        // while a static `.svg` update leaves FrameClock idle.
        let staticScene: [String: Any] = ["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 21, "n": 21, "hv": 1, "p": rect(0, 10, 50, 50)]),
        ]]
        p.apply(wireBatch([
            ["op": "create", "id": 4, "kind": "svg"],
            ["op": "svg", "id": 4, "scene": staticScene],
            ["op": "children", "id": 1, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
        ]))
        CATransaction.flush()
        let animView = try XCTUnwrap(p.views[4])
        log.removeAll()
        g.phase = .began; g.point = CGPoint(x: 20, y: 35)
        animView.hovering(g)
        XCTAssertEqual(log, ["21+"])
        XCTAssertFalse(p.hoverFollowPending)

        // Static `.svg` update (no hit animations) must not request FrameClock.
        p.apply(wireBatch([["op": "svg", "id": 4, "scene": ["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 21, "n": 21, "hv": 1, "p": rect(0, 10, 52, 50)]),
        ]]]]))
        XCTAssertFalse(p.hoverFollowPending, "static SVG update must not wake FrameClock")

        // (a) Paused animation moving slice off (20, 35) to x=[100..150].
        let now = CACurrentMediaTime() - ExactEnv.t0
        let pausedOut: [String: Any] = ["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 21, "n": 21, "hv": 1, "p": rect(0, 10, 50, 50),
                   "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                       "id": "paused-out", "k": "transform.translation.x", "v": [100.0, 100.0], "t": [0.0, 1.0],
                       "d": 1.0, "n": 1.0, "fill": 3, "s": now, "dl": 0.0, "h": 0.0,
                   ]]]]),
        ]]
        p.apply(wireBatch([["op": "svg", "id": 4, "scene": pausedOut]]))
        XCTAssertTrue(p.hoverFollowPending, "newly attached paused hit animation owes one post-commit tick")
        CATransaction.flush()
        let link = try XCTUnwrap(FrameClock.shared.link)
        FrameClock.shared.fire(link)
        XCTAssertEqual(log, ["21+", "21-"], "post-commit tick must see paused presentation moved off pointer")
        XCTAssertFalse(p.hoverFollowPending, "post-commit tick drops FrameClock once paused animation is reconciled")

        // (b) Completed forwards-filled animation moving slice 22 onto (20, 35) from x=-100.
        let forwardsIn: [String: Any] = ["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 22, "n": 22, "hv": 1, "p": rect(-100, 10, 50, 50),
                   "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                       "id": "fwd-in", "k": "transform.translation.x", "v": [0.0, 100.0], "t": [0.0, 1.0],
                       "d": 0.2, "n": 1.0, "fill": 1, "s": max(0, now - 5.0), "dl": 0.0,
                   ]]]]),
        ]]
        p.apply(wireBatch([["op": "svg", "id": 4, "scene": forwardsIn]]))
        XCTAssertTrue(p.hoverFollowPending, "completed forwards-filled animation owes one post-commit tick")
        CATransaction.flush()
        FrameClock.shared.fire(link)
        XCTAssertEqual(log, ["21+", "21-", "22+"], "post-commit tick must enter forwards-filled slice")
        XCTAssertFalse(p.hoverFollowPending)

        // (c) Delayed backwards-filled animation placing slice 23 onto (20, 35) during a 1-hour delay.
        let backwardsIn: [String: Any] = ["box": [0, 0, 200, 100], "t": identity, "els": [
            shape(["id": 23, "n": 23, "hv": 1, "p": rect(-100, 10, 50, 50),
                   "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                       "id": "bwd-in", "k": "transform.translation.x", "v": [100.0, 150.0], "t": [0.0, 1.0],
                       "d": 60.0, "n": 1.0, "fill": 3, "s": now, "dl": 3600.0,
                   ]]]]),
        ]]
        p.apply(wireBatch([["op": "svg", "id": 4, "scene": backwardsIn]]))
        XCTAssertTrue(p.hoverFollowPending, "delayed backwards-filled animation owes one post-commit tick")
        CATransaction.flush()
        FrameClock.shared.fire(link)
        XCTAssertEqual(log, ["21+", "21-", "22+", "22-", "23+"], "post-commit tick must enter backwards-filled slice")
        XCTAssertFalse(p.hoverFollowPending)
        XCTAssertTrue(p.hoverWakePending, "after post-commit tick, delayed animation arms wake timer")

        // (d) Paused `<g>` shifting +100pt containing an actively animating child reaching (130, 35).
        g.phase = .changed; g.point = CGPoint(x: 130, y: 35)
        animView.hovering(g)
        let nestedPausedActive: [String: Any] = ["box": [0, 0, 200, 100], "t": identity, "els": [
            ["id": 30, "n": 30, "g": 1, "o": 1,
             "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                 "id": "g-paused", "k": "transform.translation.x", "v": [100.0, 100.0], "t": [0.0, 1.0],
                 "d": 1.0, "n": 1.0, "fill": 3, "s": now, "dl": 0.0, "h": 0.0,
             ]]],
             "c": [
                 shape(["id": 31, "n": 31, "hv": 1, "p": rect(0, 10, 20, 50),
                        "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                            "id": "c-active", "k": "transform.translation.x", "v": [0.0, 50.0], "t": [0.0, 1.0],
                            "d": 60.0, "n": -1.0, "fill": 0, "s": now, "dl": 0.0,
                        ]]]]),
             ]],
        ]]
        p.apply(wireBatch([["op": "svg", "id": 4, "scene": nestedPausedActive]]))
        XCTAssertTrue(p.hoverFollowPending, "paused parent with active child owes post-commit tick")
        CATransaction.flush()
        FrameClock.shared.fire(link)
        XCTAssertTrue(p.hoverFollowPending, "post-commit tick must evaluate active child through flushed paused parent and keep FrameClock active")
    }
    #endif

    func testSvgSceneGroupBoundingBoxAndNestedUpcomingAnimationWakes() {
        let host = CALayer(), svg = SvgScene()
        host.addSublayer(svg.root)

        // 1. `<g pointer-events="bounding-box" hover cursor="pointer">` hits the gap between separated
        // rectangles and returns its own ID and cursor, while children still take precedence.
        svg.apply(["box": [0, 0, 120, 120], "t": identity, "els": [
            ["id": 10, "n": 10, "hv": 1, "g": 1, "gbb": 1, "cu": "pointer", "o": 1, "c": [
                shape(["id": 11, "n": 11, "hv": 1, "p": rect(10, 70, 20, 30), "cu": "grab"]),
                shape(["id": 12, "n": 12, "hv": 1, "pn": 1, "p": rect(70, 70, 20, 30), "cu": "wait"]),
            ]],
        ]], dark: false, clock: nil)
        XCTAssertTrue(svg.hasShapeCursor(rootCursor: "auto"))
        let gap = svg.pointerHit(at: CGPoint(x: 50, y: 85))
        XCTAssertEqual(gap.hover, [10], "gap between separated children must hit bounding-box group")
        XCTAssertEqual(gap.cursor, "pointer")
        let child = svg.pointerHit(at: CGPoint(x: 20, y: 85))
        XCTAssertEqual(child.hover, [11, 10], "child shape takes precedence over bounding-box group")
        XCTAssertEqual(child.cursor, "grab")
        let pnChild = svg.pointerHit(at: CGPoint(x: 80, y: 85))
        XCTAssertEqual(pnChild.hover, [10], "pointer-events:none child falls back to bounding-box group")
        XCTAssertEqual(pnChild.cursor, "pointer")
        let outside = svg.pointerHit(at: CGPoint(x: 50, y: 40))
        XCTAssertTrue(outside.hover.isEmpty)
        XCTAssertNil(outside.cursor)

        // 2. Nested upcoming animations under an active or delayed spatial parent must report `.wake`.
        let now = CACurrentMediaTime() - ExactEnv.t0
        // (a) Active parent `<g>` (0->10) + delayed child transform (0->100, dl: 3600s) reaching x=90.
        svg.apply(["box": [0, 0, 200, 60], "t": identity, "els": [
            ["id": 20, "n": 20, "g": 1, "o": 1,
             "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                 "id": "p-active", "k": "transform.translation.x", "v": [0.0, 10.0], "t": [0.0, 1.0],
                 "d": 60.0, "n": 1.0, "fill": 3, "s": now, "dl": 0.0,
             ]]],
             "c": [
                 shape(["id": 21, "n": 21, "hv": 1, "p": rect(0, 10, 20, 20),
                        "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                            "id": "c-delay", "k": "transform.translation.x", "v": [0.0, 100.0], "t": [0.0, 1.0],
                            "d": 10.0, "n": 1.0, "fill": 3, "s": now, "dl": 3600.0,
                        ]]]]),
             ]],
        ]], dark: false, clock: nil)
        XCTAssertEqual(svg.hitAnimationWatch(at: CGPoint(x: 25, y: 20)), .active)
        if case .wake(let delay) = svg.hitAnimationWatch(at: CGPoint(x: 90, y: 20)) {
            XCTAssertGreaterThan(delay, 3000)
        } else {
            XCTFail("expected .wake for delayed child transform under active parent, got \(svg.hitAnimationWatch(at: CGPoint(x: 90, y: 20)))")
        }
        XCTAssertEqual(svg.hitAnimationWatch(at: CGPoint(x: 160, y: 20)), .idle)

        // (b) Active parent `<g>` (0->10) + delayed child `path` animation reaching x=90 (dl: 3600s).
        svg.apply(["box": [0, 0, 200, 60], "t": identity, "els": [
            ["id": 22, "n": 22, "g": 1, "o": 1,
             "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                 "id": "p-active-2", "k": "transform.translation.x", "v": [0.0, 10.0], "t": [0.0, 1.0],
                 "d": 60.0, "n": 1.0, "fill": 3, "s": now, "dl": 0.0,
             ]]],
             "c": [
                 shape(["id": 23, "n": 23, "hv": 1, "p": rect(0, 10, 20, 20),
                        "a": [[
                            "id": "c-path-delay", "k": "path", "v": [rect(0, 10, 20, 20), rect(80, 10, 20, 20)], "t": [0.0, 1.0],
                            "d": 10.0, "n": 1.0, "fill": 3, "s": now, "dl": 3600.0,
                        ]]]),
             ]],
        ]], dark: false, clock: nil)
        if case .wake(let delay) = svg.hitAnimationWatch(at: CGPoint(x: 90, y: 20)) {
            XCTAssertGreaterThan(delay, 3000)
        } else {
            XCTFail("expected .wake for delayed child path under active parent, got \(svg.hitAnimationWatch(at: CGPoint(x: 90, y: 20)))")
        }

        // (c) Delayed parent `<g>` (0->50, dl: 3600s) + delayed child `<rect>` (0->50, dl: 3600s)
        // jointly reaching x=110 (20 + 50 + 50 = 120, outside either +50 alone).
        svg.apply(["box": [0, 0, 200, 60], "t": identity, "els": [
            ["id": 24, "n": 24, "g": 1, "o": 1,
             "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                 "id": "p-delay", "k": "transform.translation.x", "v": [0.0, 50.0], "t": [0.0, 1.0],
                 "d": 10.0, "n": 1.0, "fill": 3, "s": now, "dl": 3600.0,
             ]]],
             "c": [
                 shape(["id": 25, "n": 25, "hv": 1, "p": rect(0, 10, 20, 20),
                        "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                            "id": "c-delay-2", "k": "transform.translation.x", "v": [0.0, 50.0], "t": [0.0, 1.0],
                            "d": 10.0, "n": 1.0, "fill": 3, "s": now, "dl": 3600.0,
                        ]]]]),
             ]],
        ]], dark: false, clock: nil)
        if case .wake(let delay) = svg.hitAnimationWatch(at: CGPoint(x: 110, y: 20)) {
            XCTAssertGreaterThan(delay, 3000)
        } else {
            XCTFail("expected .wake for combined delayed parent+child reach at x=110, got \(svg.hitAnimationWatch(at: CGPoint(x: 110, y: 20)))")
        }
        XCTAssertEqual(svg.hitAnimationWatch(at: CGPoint(x: 150, y: 20)), .idle)

        // (d) Bounding-box `<g>` with one static rect [0..20, 0..20] and one animating rect [20..40, 80..100]
        // translating 0->80 widens the group's bounding box across the empty gap at (50, 50).
        svg.apply(["box": [0, 0, 200, 120], "t": identity, "els": [
            ["id": 26, "n": 26, "hv": 1, "g": 1, "gbb": 1, "o": 1, "c": [
                shape(["id": 27, "n": 27, "p": rect(0, 0, 20, 20)]),
                shape(["id": 28, "n": 28, "p": rect(20, 80, 20, 20),
                       "tf": ["o": [0, 0], "i": identity, "m": identity, "a": [[
                           "id": "gbb-slide", "k": "transform.translation.x", "v": [0.0, 80.0], "t": [0.0, 1.0],
                           "d": 60.0, "n": 1.0, "fill": 3, "s": now, "dl": 0.0,
                       ]]]]),
            ]],
        ]], dark: false, clock: nil)
        XCTAssertEqual(svg.hitAnimationWatch(at: CGPoint(x: 50, y: 50)), .active, "widening bounding-box group gap must stay active")
        XCTAssertEqual(svg.hitAnimationWatch(at: CGPoint(x: 150, y: 50)), .idle)
        svg.reset()
    }

    /// A bounding box (SVG 2 §8.10) counts a line's box, which has no height,
    /// and a text's character cells, not its glyph outlines.
    func testSvgSceneBoundingBoxCountsLinesAndTextCells() {
        let host = CALayer(), svg = SvgScene()
        host.addSublayer(svg.root)
        func run(_ t: String, cursor: String = "auto", passes: Bool = false) -> [String: Any] {
            var r: [String: Any] = ["t": t, "dx": 0.0, "dy": 0.0, "fs": 24.0, "fw": 400, "ff": 0, "it": 0, "ls": 0.0,
                                    "f": [0, 0, 0, 255], "s": NSNull(), "w": 0.0, "cap": 0, "join": 0, "ml": 4.0, "cu": cursor]
            if passes { r["pn"] = 1 }
            return r
        }
        let ink = [0, 0, 0, 255]
        svg.apply(["box": [0, 0, 400, 300], "t": identity, "els": [
            // Two horizontal lines, 80 apart.
            ["id": 10, "n": 10, "hv": 1, "g": 1, "gbb": 1, "cu": "pointer", "o": 1, "c": [
                shape(["id": 11, "n": 11, "p": [0, 10, 10, 1, 90, 10], "f": NSNull(), "s": ink, "w": 2]),
                shape(["id": 12, "n": 12, "p": [0, 10, 90, 1, 90, 90], "f": NSNull(), "s": ink, "w": 2]),
            ]],
            // Dashes that take no hits, whose outlines sit well below the top of their cells.
            ["id": 20, "n": 20, "hv": 1, "g": 1, "gbb": 1, "cu": "grab", "o": 1, "c": [
                ["id": 21, "n": 21, "o": 1.0, "tx": [["x": 210.0, "y": 40.0, "an": 0, "bl": 0, "runs": [run("---", passes: true)]]]],
            ]],
            // A bounding-box text in two chunks, 100 apart.
            ["id": 30, "n": 30, "hv": 1, "gbb": 1, "cu": "pointer", "o": 1.0, "tx": [
                ["x": 10.0, "y": 200.0, "an": 0, "bl": 0, "runs": [run("AB", cursor: "pointer")]],
                ["x": 110.0, "y": 200.0, "an": 0, "bl": 0, "runs": [run("CD", cursor: "help")]],
            ]],
        ]], dark: false, clock: nil)

        let between = svg.pointerHit(at: CGPoint(x: 50, y: 50))
        XCTAssertEqual(between.hover, [10], "the box between two lines is the group's")
        XCTAssertEqual(between.cursor, "pointer")
        XCTAssertTrue(svg.pointerHit(at: CGPoint(x: 50, y: 95)).hover.isEmpty)

        let font = SvgScene.systemFonts(24.0, 400, 0, false)
        let top = 40.0 - CTFontGetAscent(font).rounded() + 2
        let cellTop = svg.pointerHit(at: CGPoint(x: 212, y: top))
        XCTAssertEqual(cellTop.hover, [20], "the top of a dash's cell is in the group's box")
        XCTAssertEqual(cellTop.cursor, "grab")

        let gap = svg.pointerHit(at: CGPoint(x: 70, y: 195))
        XCTAssertEqual(gap.hover, [30], "the gap between a bounding-box text's runs is the text's")
        XCTAssertEqual(gap.cursor, "pointer")
        let onRun = svg.pointerHit(at: CGPoint(x: 115, y: 195))
        XCTAssertEqual(onRun.hover, [30])
        XCTAssertEqual(onRun.cursor, "help", "a run keeps its own cursor")
        XCTAssertTrue(svg.pointerHit(at: CGPoint(x: 70, y: 260)).hover.isEmpty)
        svg.reset()
    }
}
