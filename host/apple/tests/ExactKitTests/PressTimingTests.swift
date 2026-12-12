#if os(iOS) || os(macOS)
#if os(iOS)
import UIKit
#else
import AppKit
#endif
import ExactCore
import XCTest
@testable import ExactKit

/// An authored press's timing (LLP 1061 D7 "Timing") on UIKit and AppKit:
/// it goes in on `:active`'s `transition` and comes back on the node's, as
/// the style's `press_timing` says (host/apple/src/press.rs, whose tests
/// compile the contract); a property the governing list leaves out lands at
/// once, an edge with no list is the platform's, a release partway in
/// reverses from what shows, shortened as CSS Transitions 1 §3.1 says, and a
/// quick tap lands pressed and is let go a frame later (item 3). Each edge
/// comes at an explicit time on the host's clock, so how slowly a test runs
/// changes nothing it checks.
///   bun host/apple/build.mjs --test --only PressTimingTests   (and --ios)
final class PressTimingTests: XCTestCase {
    #if os(iOS)
    private var window: UIWindow!
    #else
    private var window: NSWindow!
    override func tearDown() { window?.close(); window = nil }
    #endif

    /// The press's first edge: well ahead of the host's clock as the fixture
    /// is made, so a pass that reads that clock (a layout's
    /// `refreshPressTranslation`) finds every edge still to come, never
    /// settled, however slowly the test runs.
    private var t0: CFTimeInterval = 0
    /// `linear` is `cubic-bezier(0, 0, 1, 1)`, whose solver gives its progress to about 1e-5.
    private let solved = 1e-4

    /// `press_timing`'s item for a cubic Bézier: duration and delay in
    /// seconds, then the curve.
    private func cubic(_ duration: Double, _ x1: Double, _ y1: Double, _ x2: Double, _ y2: Double, delay: Double = 0) -> [Double] {
        [duration, delay, 0, x1, y1, x2, y2]
    }
    private func linear(_ duration: Double, delay: Double = 0) -> [Double] { cubic(duration, 0, 0, 1, 1, delay: delay) }
    /// One edge's entries, in the order PressProperty lists them: `0` lands
    /// at once, `1` is the platform's.
    private func edge(background: Any = 0, color: Any = 0, opacity: Any = 0, translate: Any = 0, scale: Any = 0) -> [Any] {
        [background, color, opacity, translate, scale]
    }

    /// A pressable box (1), 200 × 100, with `style`, holding a text (2) that
    /// takes its colour.
    private func fixture(_ style: [String: Any]) throws -> NodeView {
        let p = Presenter()
        #if os(iOS)
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        #else
        _ = NSApplication.shared
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        #endif
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["press"],
             "style": ["background_color": [37, 99, 235, 255], "text_color": [255, 255, 255, 255]].merging(style) { $1 }],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Press"], "style": ["text_color": [255, 255, 255, 255]]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 50.0, "y": 50.0, "w": 200.0, "h": 100.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 20.0],
        ]))
        t0 = CACurrentMediaTime() + 100
        return try XCTUnwrap(p.views[1])
    }

    /// The window displayed, as one a press comes to is: AppKit puts a
    /// subview's layer in its superview's only as it displays.
    private func shown() {
        #if os(macOS)
        window.displayIfNeeded()
        #endif
    }

    /// AppKit's layer is optional, UIKit's not.
    private func layer(_ v: NodeView) -> CALayer? { v.layer }
    private func translation(_ v: NodeView) -> CAPropertyAnimation? {
        layer(v)?.animation(forKey: "pressTranslation") as? CAPropertyAnimation
    }
    private func point(_ value: Any?) -> CGPoint? {
        #if os(macOS)
        (value as? NSValue)?.pointValue
        #else
        (value as? NSValue)?.cgPointValue
        #endif
    }
    private func controlPoints(_ f: CAMediaTimingFunction?) -> [Float] {
        guard let f else { return [] }
        var points: [Float] = []
        for i in 1...2 {
            var xy: [Float] = [0, 0]
            f.getControlPoint(at: i, values: &xy)
            points += xy
        }
        return points
    }

    func testAPressGoesInOnActivesListAndComesBackOnTheNodes() throws {
        // `:active { transition: translate 60ms ease-out, scale 60ms ease-out }`
        // on a node with `transition: translate 280ms cubic-bezier(.34, 1.56, .64, 1), scale …`.
        let down = cubic(0.06, 0, 0, 0.58, 1), up = cubic(0.28, 0.34, 1.56, 0.64, 1)
        let v = try fixture(["press_translate": [0, 5], "press_scale": 0.9,
                             "press_timing": [edge(translate: down, scale: down), edge(translate: up, scale: up)]])
        v.showPress(true, at: t0)
        let going = try XCTUnwrap(translation(v) as? CABasicAnimation)
        XCTAssertEqual(going.duration, 0.06, accuracy: 1e-9)
        XCTAssertEqual(controlPoints(going.timingFunction), [0, 0, 0.58, 1])
        XCTAssertEqual(point(going.fromValue), .zero)
        XCTAssertEqual(point(going.toValue), CGPoint(x: 0, y: 5))
        XCTAssertEqual(v.press.settles, t0 + 0.06, accuracy: 1e-9, "the scale goes in on the same list")
        XCTAssertEqual(v.press.factor(at: t0 + 0.03), 1 - 0.1 * CGFloat(PressFeedback.ease(0.5, 0, 0, 0.58, 1)), accuracy: 1e-9)
        // Held all the way in, then let go.
        v.showPress(false, at: t0 + 1)
        let back = try XCTUnwrap(translation(v) as? CABasicAnimation)
        XCTAssertEqual(back.duration, 0.28, accuracy: 1e-9, "all the way in: the release's whole duration")
        XCTAssertEqual(controlPoints(back.timingFunction), [0.34, 1.56, 0.64, 1])
        XCTAssertEqual(point(back.fromValue), CGPoint(x: 0, y: 5))
        XCTAssertEqual(point(back.toValue), .zero)
        XCTAssertEqual(v.press.settles, t0 + 1.28, accuracy: 1e-9)
        XCTAssertGreaterThan(v.press.factor(at: t0 + 1.2), 1, "the release's curve overshoots rest")
    }

    func testAReleasePartwayInReversesShortenedFromWhatShows() throws {
        // In over 0.5 s and back over 0.3 s, both linear, let go 0.15 s in: 30 % of the way.
        let v = try fixture(["press_translate": [0, 5], "press_opacity": 0.5,
                             "press_timing": [edge(opacity: linear(0.5), translate: linear(0.5)),
                                              edge(opacity: linear(0.3), translate: linear(0.3))]])
        v.showPress(true, at: t0)
        v.showPress(false, at: t0 + 0.15)
        let back = try XCTUnwrap(translation(v) as? CABasicAnimation)
        XCTAssertEqual(try XCTUnwrap(point(back.fromValue)).y, 1.5, accuracy: solved, "from what shows")
        XCTAssertEqual(point(back.toValue), .zero)
        XCTAssertEqual(back.duration, 0.09, accuracy: solved, "shortened by how far in it was")
        let fade = try XCTUnwrap(layer(v)?.animation(forKey: "pressOpacity") as? CABasicAnimation)
        XCTAssertEqual(fade.duration, 0.09, accuracy: solved, "the opacity reverses on the same rule")
        XCTAssertTrue(back.isRemovedOnCompletion && fade.isRemovedOnCompletion)
        // Pressed again a third of the way back: the press reverses that
        // release from what shows, shortened by the release's progress and its own factor.
        v.showPress(true, at: t0 + 0.18)
        let again = try XCTUnwrap(translation(v) as? CABasicAnimation)
        XCTAssertEqual(try XCTUnwrap(point(again.fromValue)).y, 1, accuracy: solved)
        XCTAssertEqual(again.duration, 0.5 * (0.1 + 0.7), accuracy: solved)
    }

    func testAPropertyTheListLeavesOutLandsAtOnceAndAnUnwrittenListIsThePlatforms() throws {
        // `:active { opacity: …; translate: …; transition: translate 60ms ease-out }`, no list of the node's.
        let v = try fixture(["press_translate": [0, 5], "press_opacity": 0.5,
                             "press_timing": [edge(opacity: 0, translate: cubic(0.06, 0, 0, 0.58, 1)), edge(opacity: 1, translate: 1)]])
        v.showPress(true, at: t0)
        let held = try XCTUnwrap(layer(v)?.animation(forKey: "pressOpacity") as? CABasicAnimation)
        XCTAssertEqual(held.duration, .greatestFiniteMagnitude, "the opacity lands at once")
        XCTAssertEqual(held.fromValue as? Float, held.toValue as? Float)
        XCTAssertEqual(try XCTUnwrap(translation(v)).duration, 0.06, accuracy: 1e-9)
        v.showPress(false, at: t0 + 1)
        let fade = try XCTUnwrap(layer(v)?.animation(forKey: "pressOpacity") as? CABasicAnimation)
        XCTAssertEqual(fade.duration, PressFeedback.duration, "no list for the release: the platform's")
        XCTAssertEqual(controlPoints(fade.timingFunction), controlPoints(PressFeedback.timing))
        XCTAssertEqual(try XCTUnwrap(translation(v)).duration, PressFeedback.duration)
    }

    /// The platform's ease that takes over from `:active`'s list reverses
    /// it as an authored release would: shortened by how far in it was.
    func testThePlatformsReleaseReversesAnAuthoredPressShortened() throws {
        // `:active { transition: translate 500ms linear, scale 500ms linear }`, no list of the node's; let go 30 % in.
        let v = try fixture(["press_translate": [0, 5], "press_scale": 0.9,
                             "press_timing": [edge(translate: linear(0.5), scale: linear(0.5)), edge(translate: 1, scale: 1)]])
        v.showPress(true, at: t0)
        v.showPress(false, at: t0 + 0.15)
        let back = try XCTUnwrap(translation(v) as? CABasicAnimation)
        XCTAssertEqual(try XCTUnwrap(point(back.fromValue)).y, 1.5, accuracy: solved)
        XCTAssertEqual(back.duration, PressFeedback.duration * 0.3, accuracy: solved)
        XCTAssertEqual(controlPoints(back.timingFunction), controlPoints(PressFeedback.timing))
        XCTAssertEqual(v.press.settles, t0 + 0.15 + PressFeedback.duration * 0.3, accuracy: solved, "the scale too")
    }

    func testASpringPlaysAsItsSamplesAndEndsWhereItAims() throws {
        // `transition: translate 0s -exact-spring(400, 10, 1)`, underdamped.
        let spring: [Double] = [0, 0, 3, 400, 10, 1]
        let v = try fixture(["press_translate": [0, 5], "press_timing": [edge(translate: spring), edge(translate: spring)]])
        v.showPress(true, at: t0)
        let going = try XCTUnwrap(translation(v) as? CAKeyframeAnimation)
        let values = try XCTUnwrap(going.values).compactMap(point)
        XCTAssertEqual(values.first, .zero)
        XCTAssertEqual(values.last, CGPoint(x: 0, y: 5))
        XCTAssertTrue(values.contains { $0.y > 5 }, "it overshoots")
        XCTAssertEqual(going.keyTimes?.count, values.count)
        XCTAssertEqual(going.duration, v.pressPaint.shift.settles - t0, accuracy: 1e-9)
    }

    /// What shows through a delay is where the curve starts (CSS Transitions
    /// 1, the before phase): not where a zero duration ends, nor a
    /// `jump-start`'s first step; and a curve whose ends meet still moves.
    func testWhatShowsThroughADelayIsWhereTheCurveStarts() throws {
        let v = try fixture(["press_translate": [0, 5], "press_scale": 0.9,
                             "press_timing": [edge(translate: linear(0, delay: 0.2), scale: [0.3, 0.1, 1, 3, 0]), edge()]])
        v.showPress(true, at: t0)
        // A step of no duration plays from the edge: at rest, then it lands.
        let offset = try XCTUnwrap(translation(v) as? CAKeyframeAnimation)
        XCTAssertEqual(try XCTUnwrap(offset.values).compactMap(point), [.zero, .zero, CGPoint(x: 0, y: 5), CGPoint(x: 0, y: 5)])
        XCTAssertEqual(offset.beginTime, try XCTUnwrap(layer(v)).convertTime(t0, from: nil), accuracy: 1e-9)
        XCTAssertEqual(offset.duration, 0.2 + PressFeedback.shortest, accuracy: 1e-9, "held a moment past a jump at its end")
        XCTAssertEqual(v.pressPaint.shift.factor(at: t0 + 0.19), 0)
        XCTAssertEqual(v.pressPaint.shift.factor(at: t0 + 0.21), 1)
        // `steps(3, jump-start) 100ms`: no step until it moves, the first as it does.
        XCTAssertEqual(v.press.factor(at: t0 + 0.09), 1)
        XCTAssertEqual(v.press.factor(at: t0 + 0.11), 1 - 0.1 / 3, accuracy: 1e-9)
        XCTAssertEqual(v.press.factor(at: t0 + 0.4), 0.9)

        // `linear(1, 0, 1)`: in at pressed, through rest, and pressed again.
        let w = try fixture(["press_translate": [0, 5], "press_timing": [edge(translate: [0.2, 0, 2, 0, 1, 0.5, 0, 1, 1]), edge()]])
        w.showPress(true, at: t0)
        let bounce = try XCTUnwrap(translation(w) as? CAKeyframeAnimation)
        XCTAssertEqual(try XCTUnwrap(bounce.values).compactMap(point), [CGPoint(x: 0, y: 5), .zero, CGPoint(x: 0, y: 5)])
        XCTAssertEqual(bounce.keyTimes, [0, 0.5, 1])
    }

    /// A step lands at its own deadline, never eased into the frames before
    /// it: two keyframes at one time, read the same way when an edge
    /// interrupts it.
    func testAJumpLandsAtItsDeadline() throws {
        // `transition: translate 0s linear 2s, scale 200ms steps(4)` in `:active`.
        let v = try fixture(["press_translate": [0, 5], "press_scale": 0.9,
                             "press_timing": [edge(translate: linear(0, delay: 2), scale: [0.2, 0, 1, 4, 1]), edge()]])
        v.showPress(true, at: t0)
        // A microsecond either side of each deadline, well above the clock's rounding this far ahead.
        let us = 1e-6
        XCTAssertEqual(v.pressPaint.shift.factor(at: t0 + 2 - us), 0, "at rest until two seconds")
        XCTAssertEqual(v.pressPaint.shift.factor(at: t0 + 2 + us), 1)
        let offset = try XCTUnwrap(translation(v) as? CAKeyframeAnimation)
        let total = 2 + PressFeedback.shortest
        XCTAssertEqual(offset.keyTimes?.map(\.doubleValue), [0, 2 / total, 2 / total, 1])
        XCTAssertEqual(offset.calculationMode, .linear)
        for (riser, k) in [(0.05, 1.0), (0.1, 2), (0.15, 3), (0.2, 4)] {
            XCTAssertEqual(v.press.factor(at: t0 + riser - us), 1 - 0.025 * (k - 1), accuracy: 1e-9, "before \(riser) s")
            XCTAssertEqual(v.press.factor(at: t0 + riser + us), 1 - 0.025 * k, accuracy: 1e-9, "after \(riser) s")
        }
    }

    /// Item 3: a release before the press was presented (UIKit's delayed
    /// touches in a scroll view) lands it at its pressed values and lets it
    /// go a frame later on the release's own timing, however long the press's.
    func testAQuickTapLandsPressedAndIsLetGoAFrameLaterOnItsOwnTiming() throws {
        try XCTSkipIf(ExactEnv.agentFreezes, "the agent's frozen clock lands every press")
        // `:active { transition: translate 5s linear, scale 5s linear }` on a node with `transition: none`.
        let v = try fixture(["press_translate": [0, 5], "press_scale": 0.9,
                             "press_timing": [edge(translate: linear(5), scale: linear(5)), edge()]])
        v.showPress(true, at: t0)
        v.showPress(false, at: t0 + 0.001)
        let landed = try XCTUnwrap(translation(v) as? CABasicAnimation)
        XCTAssertEqual(point(landed.fromValue), CGPoint(x: 0, y: 5), "the offset lands")
        XCTAssertEqual(landed.duration, .greatestFiniteMagnitude)
        XCTAssertEqual(v.press.factor(at: t0 + 0.001), 0.9, "the scale lands")
        XCTAssertTrue(v.pressPaint.releaseHeld && v.press.releaseHeld)
        // The release runs on the main queue a frame later: waited for, not slept past.
        let until = Date(timeIntervalSinceNow: 2)
        while v.pressPaint.releaseHeld || v.press.releaseHeld, Date() < until { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01)) }
        XCTAssertFalse(v.pressPaint.releaseHeld || v.press.releaseHeld, "let go")
        XCTAssertNil(translation(v), "`none`: the offset goes at once")
        XCTAssertEqual(v.press.to, 1)
        XCTAssertTrue(v.press.settled(at: v.press.start), "the scale too")
    }

    /// A press whose colour and background move on different timings: the
    /// background on its fill's own colour, the text colour as a cross-fade
    /// of the layers below, neither carrying the other's timing.
    func testTheColourAndTheBackgroundEachMoveOnTheirOwnTiming() throws {
        let navy: [Double] = [29, 78, 216, 255], yellow: [Double] = [253, 224, 71, 255]
        // `transition: color 280ms linear`: the background is left out and lands at once.
        let v = try fixture(["press_background_color": navy, "press_color": yellow,
                             "press_timing": [edge(color: linear(0.28)), edge(color: linear(0.28))]])
        let face = try XCTUnwrap(layer(v))
        shown()
        v.showPress(true, at: t0)
        XCTAssertNil(face.animation(forKey: kCATransition), "no cross-fade carries the background")
        XCTAssertNil(face.animation(forKey: "pressFill"), "the background lands at once")
        let text = try XCTUnwrap(face.sublayers?.first { $0.animation(forKey: kCATransition) != nil })
        let fade = try XCTUnwrap(text.animation(forKey: kCATransition) as? CATransition)
        XCTAssertEqual(fade.duration, 0.28, accuracy: 1e-9)
        XCTAssertEqual(controlPoints(fade.timingFunction), [0, 0, 1, 1])

        // `transition: background-color 60ms linear, color 280ms linear`.
        let w = try fixture(["press_background_color": navy, "press_color": yellow,
                             "press_timing": [edge(background: linear(0.06), color: linear(0.28)),
                                              edge(background: linear(0.06), color: linear(0.28))]])
        let ground = try XCTUnwrap(layer(w))
        shown()
        w.showPress(true, at: t0)
        let fill = try XCTUnwrap(ground.animation(forKey: "pressFill") as? CABasicAnimation)
        XCTAssertEqual(fill.keyPath, "backgroundColor")
        XCTAssertEqual(fill.duration, 0.06, accuracy: 1e-9)
        let rgb = { (value: Any?) in (value as! CGColor).converted(to: CGColorSpace(name: CGColorSpace.sRGB)!, intent: .defaultIntent, options: nil)!
            .components!.map { ($0 * 255).rounded() } }
        XCTAssertEqual(rgb(fill.fromValue), [37, 99, 235, 255])
        XCTAssertEqual(rgb(fill.toValue), [29, 78, 216, 255])
        XCTAssertNil(ground.animation(forKey: kCATransition), "no cross-fade carries the background")
        XCTAssertNotNil(ground.sublayers?.first { ($0.animation(forKey: kCATransition) as? CATransition)?.duration == 0.28 })
        // A batch under it ends the cross-fade below, not the fill's own motion.
        w.endPressCrossFade()
        XCTAssertNil(ground.sublayers?.first { $0.animation(forKey: kCATransition) != nil })
        XCTAssertNotNil(ground.animation(forKey: "pressFill"))
    }

    /// A background on its own fill keeps that track when the press turns,
    /// though the colour then shares its timing; and a background on a curve
    /// no cross-fade can play moves on its own fill.
    func testAFillKeepsItsOwnTrackWhenThePressTurns() throws {
        let navy: [Double] = [29, 78, 216, 255], yellow: [Double] = [253, 224, 71, 255]
        // In: `background-color 500ms linear, color 300ms linear 200ms`; back: both 300ms linear. Let go 150 ms in.
        let v = try fixture(["press_background_color": navy, "press_color": yellow,
                             "press_timing": [edge(background: linear(0.5), color: linear(0.3, delay: 0.2)),
                                              edge(background: linear(0.3), color: linear(0.3))]])
        let ground = try XCTUnwrap(layer(v))
        shown()
        v.showPress(true, at: t0)
        v.showPress(false, at: t0 + 0.15)
        let fill = try XCTUnwrap(ground.animation(forKey: "pressFill") as? CABasicAnimation)
        XCTAssertEqual(fill.duration, 0.09, accuracy: solved, "reversed from 30 %, shortened")
        let rgb = { (value: Any?) in (value as! CGColor).converted(to: CGColorSpace(name: CGColorSpace.sRGB)!, intent: .defaultIntent, options: nil)!
            .components!.map { $0 * 255 } }
        XCTAssertEqual(rgb(fill.fromValue)[2], 235 + (216 - 235) * 0.3, accuracy: 0.05)
        XCTAssertEqual(rgb(fill.toValue).map { $0.rounded() }, [37, 99, 235, 255])
        XCTAssertNil(ground.animation(forKey: kCATransition))
        XCTAssertNil(ground.sublayers?.first { $0.animation(forKey: kCATransition) != nil }, "the colour never moved")

        // `transition: background-color 200ms steps(1)`: it holds, then jumps as the step ends.
        let w = try fixture(["press_background_color": navy, "press_timing": [edge(background: [0.2, 0, 1, 1, 1]), edge()]])
        let stepped = try XCTUnwrap(layer(w))
        shown()
        w.showPress(true, at: t0)
        XCTAssertNil(stepped.animation(forKey: kCATransition), "no cross-fade eases a step")
        let jump = try XCTUnwrap(stepped.animation(forKey: "pressFill") as? CAKeyframeAnimation)
        let total = 0.2 + PressFeedback.shortest
        XCTAssertEqual(jump.keyTimes?.map(\.doubleValue), [0, 0.2 / total, 0.2 / total, 1])
        XCTAssertEqual(try XCTUnwrap(jump.values).map { rgb($0).map { $0.rounded() } },
                       [[37, 99, 235, 255], [37, 99, 235, 255], [29, 78, 216, 255], [29, 78, 216, 255]])
    }

    /// A colour on a curve a cross-fade cannot play still waits out its
    /// delay: the fade runs from where it starts moving to its end.
    func testAColoursCrossFadeWaitsOutItsDelay() throws {
        let v = try fixture(["press_color": [253, 224, 71, 255], "press_timing": [edge(color: [0.2, 0.1, 1, 4, 1]), edge()]])
        let face = try XCTUnwrap(layer(v))
        shown()
        v.showPress(true, at: t0)
        let fade = try XCTUnwrap(face.animation(forKey: kCATransition) as? CATransition)
        XCTAssertEqual(fade.beginTime, face.convertTime(t0 + 0.1, from: nil), accuracy: 1e-9)
        XCTAssertEqual(fade.duration, 0.2, accuracy: 1e-9)
        XCTAssertEqual(fade.fillMode, .backwards)
    }

    /// A press's timing is not a pressed value: a native control that can
    /// show only an active colour takes it with a `transition` written.
    func testATimedActiveColourIsNoRefusedProperty() throws {
        let v = try fixture(["press_color": [253, 224, 71, 255], "press_timing": [edge(color: linear(0.1)), edge(color: linear(0.1))]])
        XCTAssertEqual(NativeButtonState(v).style.keys.sorted(), ["press_color"])
        XCTAssertNotNil(NativeButtonState(v).timing)
        XCTAssertTrue(v.rejectNativeActiveProperties(on: "UIBarButtonItem", supporting: ["press_color"]))
    }

    /// Item 3 on a native control: a timed release before the press was
    /// presented lands the overrides pressed, holds them through any update
    /// in that frame, and asks to be shown again when the release is due.
    func testANativeControlsQuickTapLandsPressedAndIsLetGoAFrameLater() throws {
        try XCTSkipIf(ExactEnv.agentFreezes, "the agent's frozen clock lands every press")
        t0 = CACurrentMediaTime() + 100
        let layer = CALayer()
        layer.bounds = CGRect(x: 0, y: 0, width: 100, height: 40)
        var motion = ActiveMotion()
        // The issue's `Press`: in on 60 ms `ease-out`, back on 280 ms with its overshoot.
        let press: NodeStyle = ["press_translate": [0, 5],
                                "press_timing": [[0, 0, 0, [0.06, 0, 0, 0, 0, 0.58, 1], 0], [0, 0, 0, [0.28, 0, 0, 0.34, 1.56, 0.64, 1], 0]]]
        var due: [CFTimeInterval] = []
        let asked = expectation(description: "shown again")
        func present(_ down: Bool, at t: CFTimeInterval) {
            ActivePresentation.apply(press, timing: press["press_timing"], to: layer, down: down, motion: &motion, at: t) {
                due.append($0)
                asked.fulfill()
            }
        }
        let offset = { try XCTUnwrap(layer.animation(forKey: "pressTranslation") as? CABasicAnimation) }
        present(true, at: t0)
        present(false, at: t0 + 0.001)
        present(false, at: t0 + 0.002)
        XCTAssertEqual(point(try offset().fromValue), CGPoint(x: 0, y: 5), "landed pressed")
        XCTAssertEqual(try offset().duration, .greatestFiniteMagnitude)
        wait(for: [asked], timeout: 2)
        XCTAssertEqual(due.count, 1)
        XCTAssertEqual(due[0], t0 + PressFeedback.unseen, accuracy: 1e-9)
        present(false, at: due[0])
        XCTAssertEqual(try offset().duration, 0.28, accuracy: 1e-9, "let go on the whole release")
        XCTAssertEqual(point(try offset().fromValue), CGPoint(x: 0, y: 5))
        XCTAssertEqual(try offset().beginTime, layer.convertTime(due[0], from: nil), accuracy: 1e-9)
    }

    func testANativeControlsActiveOverridesMoveOnTheirListsAndLandWithout() throws {
        func opacity(_ layer: CALayer) throws -> CABasicAnimation {
            try XCTUnwrap(layer.animation(forKey: "nativeActiveOpacity") as? CABasicAnimation)
        }
        func present(_ style: NodeStyle, on layer: CALayer, down: Bool, motion: inout ActiveMotion, at t: CFTimeInterval) {
            ActivePresentation.apply(style, timing: style["press_timing"], to: layer, down: down, motion: &motion, at: t) { _ in }
        }
        t0 = CACurrentMediaTime() + 100
        let layer = CALayer()
        layer.bounds = CGRect(x: 0, y: 0, width: 100, height: 40)
        var motion = ActiveMotion()
        let timed: NodeStyle = ["press_opacity": 0.5, "press_timing": [[0, 0, [0.06, 0, 0, 0, 0, 0.58, 1], 0, 0], [0, 0, [0.2, 0, 0, 0.25, 0.1, 0.25, 1], 0, 0]]]
        present(timed, on: layer, down: true, motion: &motion, at: t0)
        XCTAssertEqual(try opacity(layer).duration, 0.06, accuracy: 1e-9)
        XCTAssertEqual(try opacity(layer).toValue as? Float, -0.5)
        present(timed, on: layer, down: false, motion: &motion, at: t0 + 1)
        XCTAssertEqual(try opacity(layer).duration, 0.2, accuracy: 1e-9)
        XCTAssertEqual(try opacity(layer).toValue as? Float, 0)

        // `:active`'s list alone: in on it, back on the platform's, as on a custom node.
        let inOnly = CALayer()
        var going = ActiveMotion()
        let active: NodeStyle = ["press_opacity": 0.5, "press_timing": [[0, 0, [0.06, 0, 0, 0, 0, 0.58, 1], 0, 0], [0, 0, 1, 0, 0]]]
        present(active, on: inOnly, down: true, motion: &going, at: t0)
        XCTAssertEqual(try opacity(inOnly).duration, 0.06, accuracy: 1e-9)
        present(active, on: inOnly, down: false, motion: &going, at: t0 + 1)
        XCTAssertEqual(try opacity(inOnly).duration, PressFeedback.duration)
        XCTAssertEqual(controlPoints(try opacity(inOnly).timingFunction), controlPoints(PressFeedback.timing))

        // No list written: the override lands at once both ways, adding no curve.
        let untimed = CALayer()
        var still = ActiveMotion()
        present(["press_opacity": 0.5], on: untimed, down: true, motion: &still, at: t0)
        XCTAssertEqual(try opacity(untimed).duration, .greatestFiniteMagnitude)
        XCTAssertEqual(try opacity(untimed).toValue as? Float, -0.5)
        present(["press_opacity": 0.5], on: untimed, down: false, motion: &still, at: t0 + 1)
        XCTAssertNil(untimed.animation(forKey: "nativeActiveOpacity"))
    }
}
#endif
