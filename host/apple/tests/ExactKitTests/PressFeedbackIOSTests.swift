#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactFlights

/// Press feedback (LLP 1061 D2): the host eases a pressed node to its
/// `press_scale` and back, folded into the transform the motion engine
/// writes, so neither overwrites the other. UIKit, so a simulator runs it:
///   bun host/apple/build.mjs --test --ios
final class PressFeedbackIOSTests: XCTestCase {
    private var window: UIWindow!
    override func tearDown() {
        window?.isHidden = true; window = nil
        super.tearDown()
    }

    private func fixture(style: [String: Any] = ["press_scale": 0.97], handlers: [String] = ["press"]) throws -> (Presenter, NodeView) {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "button", "handlers": handlers, "style": style],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 50.0, "y": 50.0, "w": 200.0, "h": 100.0],
        ]))
        return (p, try XCTUnwrap(p.views[1]))
    }

    func testPressMultipliesBothScaleAxes() throws {
        let (p, v) = try fixture(style: ["press_scale": 0.5, "transform_origin": [0.0, 0.0]])
        p.apply(wireBatch([["op": "present", "id": 1, "property": "scale", "x": 2.0, "y": 0.5]]))
        let unpressed = v.drawnPoint(.zero)
        v.press = PressFeedback(from: 0.5, to: 0.5, start: 0)
        v.layoutOffset = CGPoint(x: 7, y: 11)
        v.applyTransform()
        let t = v.transform
        XCTAssertEqual(t.a, 1, accuracy: 1e-9)
        XCTAssertEqual(t.d, 0.25, accuracy: 1e-9)
        let origin = v.drawnPoint(.zero)
        XCTAssertEqual(origin.x, unpressed.x + 7, accuracy: 1e-6)
        XCTAssertEqual(origin.y, unpressed.y + 11, accuracy: 1e-6)
        v.rebind(99)
        XCTAssertEqual(v.scale, CGPoint(x: 1, y: 1), "pool reuse resets both axes")
    }

    func testTheEaseIsCSSCubicBezier() {
        // cubic-bezier(.16, 1, .3, 1), sampled by bisection off-device.
        for (x, y) in [(0.0, 0.0), (0.1, 0.49439), (0.25, 0.82562), (0.5, 0.97178), (0.75, 0.99768), (1.0, 1.0)] {
            XCTAssertEqual(PressFeedback.ease(x), y, accuracy: 1e-4, "x = \(x)")
        }
    }

    func testPressingEasesToThePressScaleAndReleasingEasesBack() throws {
        let (_, v) = try fixture()
        v.pressed = true
        XCTAssertEqual(v.press.to, 0.97)
        let start = v.press.start
        XCTAssertEqual(v.press.factor(at: start), 1, accuracy: 1e-9, "no jump at touch-down")
        XCTAssertEqual(v.press.factor(at: start + PressFeedback.duration), 0.97, accuracy: 1e-9)
        // Released a third of the way in: the way back starts where it was.
        let mid = start + PressFeedback.duration / 3
        let there = v.press.factor(at: mid)
        v.press.aim(1, at: mid)
        XCTAssertEqual(v.press.from, there, accuracy: 1e-12)
        XCTAssertEqual(v.press.factor(at: mid), there, accuracy: 1e-12)
        v.pressed = false
        XCTAssertEqual(v.press.to, 1)
    }

    func testReducedMotionKeepsThePress() throws {
        let previous = DisplayPreferences.agent
        defer { DisplayPreferences.agent = previous }
        DisplayPreferences.agent = (reducedMotion: true, reducedTransparency: false)
        let (_, v) = try fixture()
        v.pressed = true
        XCTAssertEqual(v.press.to, 0.97)
        v.press.start -= 1
        v.applyTransform()
        XCTAssertEqual(v.transform.a, 0.97, accuracy: 1e-9)
        v.pressed = false
        XCTAssertEqual(v.press.to, 1)
    }

    /// LLP 1061 D7 "Timing" item 2: the platform's timing is UIKit's default
    /// spring, as `UIView.animate` with no timing arguments adds it. This
    /// pins what UIKit adds on the runtime it runs on.
    @MainActor func testThePlatformsChangeIsUIKitsDefaultSpring() throws {
        let spring = try XCTUnwrap(PlatformChange.animation() as? CASpringAnimation, "UIKit's default is a spring")
        XCTAssertEqual(spring.perceptualDuration, 0.5, accuracy: 0.01)
        XCTAssertEqual(spring.bounce, 0, accuracy: 0.01)
        XCTAssertNil(spring.delegate, "no UIKit completion rides on a copy")
        XCTAssertTrue(spring.isRemovedOnCompletion)
    }

    /// Core Animation's out-of-process render server clamps positive additive
    /// opacity contributions on an opaque layer, turning a separate hold +
    /// positive counter-edge into a 1-frame snap even while in-process
    /// `presentation()?.opacity` eases. Every additive opacity animation on
    /// `layer` must therefore stay `<= 0`.
    private func assertNoPositiveAdditiveOpacity(_ layer: CALayer, file: StaticString = #filePath, line: UInt = #line) {
        func check(_ animation: CAAnimation, key: String) {
            if let group = animation as? CAAnimationGroup {
                for child in group.animations ?? [] { check(child, key: key) }
                return
            }
            if let keyframe = animation as? CAKeyframeAnimation, keyframe.keyPath == "opacity", keyframe.isAdditive {
                for value in keyframe.values ?? [] {
                    if let number = value as? NSNumber {
                        XCTAssertLessThanOrEqual(number.floatValue, 0, "additive opacity keyframe \(key) must be <= 0", file: file, line: line)
                    }
                }
                return
            }
            guard let basic = animation as? CABasicAnimation, basic.keyPath == "opacity", basic.isAdditive else { return }
            if let from = basic.fromValue as? NSNumber {
                XCTAssertLessThanOrEqual(from.floatValue, 0, "additive opacity \(key) fromValue must be <= 0", file: file, line: line)
            }
            if let to = basic.toValue as? NSNumber {
                XCTAssertLessThanOrEqual(to.floatValue, 0, "additive opacity \(key) toValue must be <= 0", file: file, line: line)
            }
            if let by = basic.byValue as? NSNumber {
                XCTAssertLessThanOrEqual(by.floatValue, 0, "additive opacity \(key) byValue must be <= 0", file: file, line: line)
            }
        }
        for key in layer.animationKeys() ?? [] {
            if let animation = layer.animation(forKey: key) { check(animation, key: key) }
        }
    }

    private func freeze(_ layer: CALayer) -> (CFTimeInterval) throws -> Float {
        let origin = layer.convertTime(CACurrentMediaTime(), from: nil)
        layer.speed = 0
        layer.timeOffset = origin
        return { offset in
            layer.timeOffset = origin + offset
            CATransaction.flush()
            return try XCTUnwrap(layer.presentation()).opacity
        }
    }

    /// LLP 1115: a node that declares no feedback gets the platform's, a dim
    /// (UIKit's custom button), never a scale; the dim is additive and stays
    /// non-positive (never clamped by the render server), so the model's alpha
    /// stays the engine's. It eases both ways on UIKit's default spring.
    func testANodeWithoutTheRowDimsAsUIKitDoes() throws {
        let (_, v) = try fixture(style: [:])
        let at = freeze(v.layer)
        v.pressed = true
        XCTAssertTrue(v.press.idle, "no scale")
        XCTAssertTrue(v.transform.isIdentity)
        XCTAssertEqual(v.alpha, 1, "the model is untouched")
        assertNoPositiveAdditiveOpacity(v.layer)
        XCTAssertGreaterThan(try at(0), NodeView.dimmedOpacity + 0.05, "not landed at once")
        let midIn = try at(0.08)
        XCTAssertLessThan(midIn, 0.98, "already moving in")
        XCTAssertGreaterThan(midIn, NodeView.dimmedOpacity + 0.05, "still mid-ease")
        XCTAssertEqual(try at(1.5), NodeView.dimmedOpacity, accuracy: 0.01, "settled and held dimmed")
        // Released: eases smoothly back to 1.
        v.pressed = false
        assertNoPositiveAdditiveOpacity(v.layer)
        XCTAssertEqual(try at(1.5), NodeView.dimmedOpacity, accuracy: 0.02, "not lifted at once")
        let midOut = try at(1.58)
        XCTAssertGreaterThan(midOut, NodeView.dimmedOpacity + 0.03, "moving back up")
        XCTAssertLessThan(midOut, 0.98, "still easing out")
        XCTAssertEqual(try at(3.0), 1, accuracy: 1e-3, "lifted cleanly")
    }

    /// A release mid-press and a re-press mid-release both move from where the
    /// dim shows, with no jump and never using positive additive opacity.
    func testAReleaseMidPressLiftsFromWhereTheDimShows() throws {
        let (_, v) = try fixture(style: [:])
        let at = freeze(v.layer)
        v.pressed = true
        _ = try at(0)
        let before = try at(0.08)
        XCTAssertLessThan(before, 0.98, "already moving in")
        XCTAssertGreaterThan(before, NodeView.dimmedOpacity + 0.05, "still mid-ease")
        v.pressed = false
        assertNoPositiveAdditiveOpacity(v.layer)
        let after = try at(0.08)
        XCTAssertEqual(after, before, accuracy: 0.02, "no jump at the release")
        // Re-press mid-release: turns back down from wherever it currently shows.
        let midLift = try at(0.14)
        XCTAssertGreaterThan(midLift, before, "lifting before re-press")
        v.pressed = true
        assertNoPositiveAdditiveOpacity(v.layer)
        let afterRepress = try at(0.14)
        XCTAssertEqual(afterRepress, midLift, accuracy: 0.02, "no jump at re-press")
        XCTAssertEqual(try at(1.6), NodeView.dimmedOpacity, accuracy: 0.01, "dimmed again")
    }

    /// LLP 1061 D7 "Timing" item 3: a quick tap in a scroll view arrives
    /// with its down and up in one turn (`delaysContentTouches`): it lands
    /// dimmed for one frame after commit (surviving unrelated style ops), then
    /// lifts on UIKit's curve; a press again during that frame keeps it dimmed.
    func testAQuickTapLandsDimmedAndLiftsAFrameLater() throws {
        let (p, v) = try fixture(style: [:])
        let at = freeze(v.layer)
        v.pressed = true
        v.pressed = false
        // An unrelated style op from the press handler must not erase the quick tap.
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["background_color": [0, 255, 0, 255]]]]))
        assertNoPositiveAdditiveOpacity(v.layer)
        XCTAssertEqual(try at(0), NodeView.dimmedOpacity, accuracy: 0.01, "lands dimmed at commit")
        XCTAssertEqual(try at(PressFeedback.unseen * 0.5), NodeView.dimmedOpacity, accuracy: 0.01, "holds dimmed through its frame")
        let midLift = try at(PressFeedback.unseen + 0.08)
        XCTAssertGreaterThan(midLift, NodeView.dimmedOpacity + 0.03, "lifts after its frame")
        XCTAssertLessThan(midLift, 0.98, "eases back rather than snapping")
        XCTAssertEqual(try at(1.5), 1, accuracy: 1e-3, "quick tap lifts cleanly")
        // Re-press while the deferred release is still holding dimmed: keeps it dimmed.
        v.pressed = true
        v.pressed = false
        XCTAssertEqual(try at(1.5), NodeView.dimmedOpacity, accuracy: 0.01)
        v.pressed = true
        assertNoPositiveAdditiveOpacity(v.layer)
        XCTAssertEqual(try at(1.5), NodeView.dimmedOpacity, accuracy: 0.01, "stays dimmed without re-easing from 1")
        XCTAssertEqual(try at(1.58), NodeView.dimmedOpacity, accuracy: 0.01)
    }

    /// Unrelated per-frame style updates (such as paint motion) must not
    /// restart or stall an in-flight dim ease.
    func testAnUnrelatedStyleOpMidEaseLeavesTheDimCurveAlone() throws {
        let (p, v) = try fixture(style: [:])
        let at = freeze(v.layer)
        v.pressed = true
        assertNoPositiveAdditiveOpacity(v.layer)
        _ = try at(0)
        let early = try at(0.08)
        for i in 1...12 {
            p.apply(wireBatch([["op": "style", "id": 1, "style": ["background_color": [0, i * 20, 0, 255]]]]))
            _ = try at(0.08 + Double(i) * 0.01)
        }
        assertNoPositiveAdditiveOpacity(v.layer)
        XCTAssertLessThan(try at(0.20), early - 0.12, "unrelated style ops must not stall the ease")
    }

    /// Synchronous main-thread work before transaction commit (such as pushing
    /// a route, or a stall between touch-down and touch-up in one turn) must
    /// not eat a release's lift or a quick tap's dimmed landing.
    func testAReleaseAfterPreCommitWorkStartsFromDimmedOpacity() throws {
        let (_, v) = try fixture(style: [:])
        v.dimPress(true, instantly: true)
        CATransaction.flush()
        XCTAssertEqual(try XCTUnwrap(v.layer.presentation()).opacity, NodeView.dimmedOpacity, accuracy: 0.01)
        v.dimPress(false)
        assertNoPositiveAdditiveOpacity(v.layer)
        Thread.sleep(forTimeInterval: 0.08)
        CATransaction.flush()
        XCTAssertLessThanOrEqual(try XCTUnwrap(v.layer.presentation()).opacity, NodeView.dimmedOpacity + 0.02, "release ease starts at commit, not before push work")
        // A stall between down and up before commit still takes the quick-tap path, and survives pre-commit work.
        v.dimPress(false, instantly: true)
        CATransaction.flush()
        v.pressed = true
        Thread.sleep(forTimeInterval: 0.03)
        v.pressed = false
        assertNoPositiveAdditiveOpacity(v.layer)
        Thread.sleep(forTimeInterval: 0.04)
        CATransaction.flush()
        XCTAssertEqual(try XCTUnwrap(v.layer.presentation()).opacity, NodeView.dimmedOpacity, accuracy: 0.01, "quick tap still lands dimmed after pre-commit stalls")
    }

    /// Changing opacity mid-dim scales cleanly from the previous base without
    /// snapping off, flashing back to full dim, or introducing positive additive
    /// opacity on out-of-range opacity values.
    func testRefreshDimOpacityRescalesActiveDim() throws {
        let (p, v) = try fixture(style: [:])
        let at = freeze(v.layer)
        v.dimPress(true, instantly: true)
        XCTAssertEqual(try at(0), NodeView.dimmedOpacity, accuracy: 0.01)
        // Opacity drop while settled: stays proportionally dimmed without snapping undimmed.
        p.apply(wireBatch([["op": "present", "id": 1, "property": "opacity", "x": 0.5]]))
        assertNoPositiveAdditiveOpacity(v.layer)
        XCTAssertEqual(try at(0), 0.5 * NodeView.dimmedOpacity, accuracy: 0.01, "no snap-off on opacity drop")
        // Opacity rise while nearly lifted: stays nearly lifted without flashing to full dim.
        v.dimPress(false)
        _ = try at(0)
        let nearlyUp = try at(0.45)
        XCTAssertGreaterThan(nearlyUp, 0.485)
        p.apply(wireBatch([["op": "present", "id": 1, "property": "opacity", "x": 1.0]]))
        assertNoPositiveAdditiveOpacity(v.layer)
        XCTAssertGreaterThan(try at(0.45), 0.96, "no flash back to full dim on opacity rise")
        // Out-of-range undershooting and overshooting opacity stay non-positive and clamped.
        v.dimPress(false, instantly: true)
        p.apply(wireBatch([["op": "present", "id": 1, "property": "opacity", "x": -0.5]]))
        v.pressed = true
        assertNoPositiveAdditiveOpacity(v.layer)
        v.pressed = false
        assertNoPositiveAdditiveOpacity(v.layer)
        p.apply(wireBatch([["op": "present", "id": 1, "property": "opacity", "x": 1.5]]))
        v.dimPress(true, instantly: true)
        assertNoPositiveAdditiveOpacity(v.layer)
        XCTAssertEqual(try at(0.45), v.layer.opacity - (1 - NodeView.dimmedOpacity), accuracy: 0.01, "the dim's depth comes from an opacity clamped to 1")
    }

    /// A placed canvas child (`drawnElsewhere`) pins `layer.opacity` to 1 while
    /// keeping `ownOpacity`: its dim eases in and lifts from its shown offset
    /// with no jump.
    func testADrawnElsewhereLayerEasesInAndLiftsWithoutJumping() throws {
        let (p, v) = try fixture(style: [:])
        let nodeLayer = try XCTUnwrap(v.layer as? NodeLayer)
        let at = freeze(v.layer)
        p.apply(wireBatch([["op": "present", "id": 1, "property": "opacity", "x": 0.5]]))
        nodeLayer.drawnElsewhere = true
        v.pressed = true
        assertNoPositiveAdditiveOpacity(v.layer)
        _ = try at(0)
        let expectedDim = 1 - 0.5 * (1 - NodeView.dimmedOpacity)
        let midIn = try at(0.08)
        XCTAssertLessThan(midIn, 0.99, "moving in")
        XCTAssertGreaterThan(midIn, expectedDim + 0.03, "mid-ease")
        v.pressed = false
        assertNoPositiveAdditiveOpacity(v.layer)
        XCTAssertEqual(try at(0.08), midIn, accuracy: 0.02, "no jump on mid-ease release")
        let midOut = try at(0.16)
        XCTAssertGreaterThan(midOut, midIn, "eases back up")
        XCTAssertEqual(try at(1.6), 1, accuracy: 1e-3, "lifts cleanly to 1")
    }

    /// The finger leaving the box lifts the dim, re-entering dims again; a
    /// cancel (a pan the scroll view takes) lifts it.
    func testTheDimFollowsTheFingerAndACancel() throws {
        let (_, v) = try fixture(style: [:])
        v.pressed = true
        v.pressFollows(inside: false)
        XCTAssertNil(v.press.dimmedAt)
        v.pressFollows(inside: true)
        XCTAssertNotNil(v.press.dimmedAt)
        v.touchesCancelled([], with: nil)
        XCTAssertFalse(v.pressed)
        XCTAssertNil(v.press.dimmedAt)
    }

    /// Author > platform: any written press scale (1 included) or pointer
    /// handlers of its own are the author's feedback; a scrim over the window
    /// shows none; a native button is UIKit's own.
    func testTheAuthorsFeedbackAndScrimsGetNoDim() throws {
        let (_, scaled) = try fixture(style: ["press_scale": 1])
        scaled.pressed = true
        XCTAssertNil(scaled.layer.animation(forKey: "pressDim"))
        XCTAssertFalse(scaled.platformPressDims)
        let (_, plain) = try fixture(style: [:])
        XCTAssertTrue(plain.platformPressDims)
        let (_, own) = try fixture(style: [:], handlers: ["press", "pointerdown"])
        XCTAssertFalse(own.platformPressDims)
        let (q, scrim) = try fixture(style: [:])
        q.apply(wireBatch([["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0]]))
        XCTAssertFalse(scrim.platformPressDims)
        scrim.pressed = true
        XCTAssertNil(scrim.layer.animation(forKey: "pressDim"))
    }

    /// A view taken for another node drops a dim still showing.
    func testRebindingDropsTheDim() throws {
        let (_, v) = try fixture(style: [:])
        v.pressed = true
        v.stopPressEase()
        XCTAssertNil(v.layer.animation(forKey: "pressDim"))
        XCTAssertNil(v.press.dimmedAt)
    }

    func testThePressFoldsIntoTheEnginesScaleAndSurvivesItsWrites() throws {
        let (p, v) = try fixture()
        // Held at the pressed scale.
        v.press = PressFeedback(from: 0.97, to: 0.97, start: 0)
        p.apply(wireBatch([["op": "present", "id": 1, "property": "scale", "x": 2.0, "y": 2.0]]))
        XCTAssertEqual(v.transform.a, 2 * 0.97, accuracy: 1e-9, "the engine's write keeps the press")
        XCTAssertEqual(v.transform.d, 2 * 0.97, accuracy: 1e-9)
        // A relayout sets the frame untransformed, then the presentation back.
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 60.0, "y": 50.0, "w": 200.0, "h": 100.0]]))
        XCTAssertEqual(v.transform.a, 2 * 0.97, accuracy: 1e-9)
        XCTAssertEqual(v.center, CGPoint(x: 160, y: 100), "about the centre")
        // Idle again: exactly the engine's value.
        v.press = PressFeedback()
        v.applyTransform()
        XCTAssertEqual(v.transform, CGAffineTransform(scaleX: 2, y: 2))
    }

    /// D7 "Timing" item 3: a quick tap in a scroll view arrives late, its
    /// down and up in one turn (`delaysContentTouches`). The press lands at
    /// once and is let go a frame later, so the tap shows, as a UIButton's
    /// highlight does.
    func testAReleaseBeforeThePressWasSeenLandsItAndLetsGoAFrameLater() throws {
        let (_, v) = try fixture()
        v.pressed = true
        v.pressed = false
        XCTAssertTrue(v.press.releaseHeld)
        XCTAssertEqual(v.press.to, 0.97)
        XCTAssertEqual(v.pressFactor, 0.97, "landed pressed")
        XCTAssertNil(v.layer.animation(forKey: "press"), "at once")
        // The release runs on the main queue a frame later: waited for, not slept past.
        let until = Date(timeIntervalSinceNow: 2)
        while v.press.releaseHeld, Date() < until { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01)) }
        XCTAssertFalse(v.press.releaseHeld)
        XCTAssertEqual(v.press.to, 1, "then released")
        RunLoop.main.run(until: Date(timeIntervalSinceNow: PressFeedback.duration + 0.1))
        XCTAssertTrue(v.press.idle)
        XCTAssertTrue(v.transform.isIdentity)
        // A press already on screen releases at once.
        v.pressed = true
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        v.pressed = false
        XCTAssertFalse(v.press.releaseHeld)
        XCTAssertEqual(v.press.to, 1)
    }

    /// The press is Core Animation's (D2): the model takes the pressed scale
    /// at once and an additive animation eases the difference on the render
    /// server, so no frame of it runs on the main thread. At touch-down the
    /// screen still shows the unpressed box — about the origin, under a
    /// rotation and a translation.
    func testThePressEasesOnTheRenderServerFromWhatShows() throws {
        let (p, v) = try fixture(style: ["press_scale": 0.5, "transform_origin": [["pct": 0], ["pct": 0]]])
        p.apply(wireBatch([["op": "present", "id": 1, "property": "rotate", "x": 30.0],
                           ["op": "present", "id": 1, "property": "translate", "x": 20.0, "y": 10.0]]))
        let unpressed = v.transform
        v.pressed = true
        XCTAssertEqual(v.transform.a, unpressed.a * 0.5, accuracy: 1e-9, "the model is the pressed box at once")
        let ease = try XCTUnwrap(v.layer.animation(forKey: "press") as? CABasicAnimation)
        XCTAssertTrue(ease.isAdditive)
        XCTAssertEqual(ease.duration, PressFeedback.duration)
        let from = try XCTUnwrap(ease.fromValue as? CATransform3D)
        let shown = CATransform3DGetAffineTransform(CATransform3DConcat(from, CATransform3DMakeAffineTransform(v.transform)))
        for (x, y) in [(shown.a, unpressed.a), (shown.b, unpressed.b), (shown.c, unpressed.c), (shown.d, unpressed.d), (shown.tx, unpressed.tx), (shown.ty, unpressed.ty)] {
            XCTAssertEqual(x, y, accuracy: 1e-9, "touch-down shows the unpressed box")
        }
        // Whatever instant Core Animation presents, it is the box at some
        // factor about the origin — composed before the model, not after it.
        CATransaction.flush()
        func pressOnScreen() -> CGAffineTransform? {
            // Earlier releases deliberately hold until the shortest flash ends.
            guard CACurrentMediaTime() - v.press.start >= PressFeedback.unseen,
                  let shown = v.layer.presentation()?.affineTransform() else { return nil }
            let factor = hypot(shown.a, shown.b) / hypot(unpressed.a, unpressed.b)
            return (0.5...0.99).contains(factor) ? shown : nil
        }
        let deadline = Date().addingTimeInterval(10)
        while pressOnScreen() == nil, Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
        }
        let presented = try XCTUnwrap(pressOnScreen(), "the render server presented the press")
        let f = hypot(presented.a, presented.b) / hypot(unpressed.a, unpressed.b)
        let o = v.transformOriginPoint, d = CGPoint(x: o.x - v.bounds.midX, y: o.y - v.bounds.midY)
        let atF = CGAffineTransform(translationX: d.x, y: d.y).scaledBy(x: f, y: f).translatedBy(x: -d.x, y: -d.y).concatenating(unpressed)
        XCTAssertTrue((0.5...0.99).contains(f), "mid-ease: \(f)")
        XCTAssertEqual(presented.tx, atF.tx, accuracy: 1e-3, "Core Animation composes it as the model's, not after it")
        XCTAssertEqual(presented.ty, atF.ty, accuracy: 1e-3)
        // A release mid-ease starts from what shows: no jump.
        let pressing = v.press
        v.pressed = false
        XCTAssertEqual(v.transform, unpressed, "released: the model is the engine's alone")
        let back = try XCTUnwrap(v.layer.animation(forKey: "press") as? CABasicAnimation)
        let backFrom = CATransform3DGetAffineTransform(try XCTUnwrap(back.fromValue as? CATransform3D))
        XCTAssertEqual(backFrom.a, pressing.factor(at: v.press.start), accuracy: 1e-9,
                       "the factor at the recorded release instant")
    }

    /// The render server's ease follows the box, and only the box: one that
    /// resizes mid-press eases about its new origin with its progress kept,
    /// and a view taken for another node carries none of it.
    func testThePressEaseFollowsTheBoxAndNotItsNextNode() throws {
        let (p, v) = try fixture(style: ["press_scale": 0.5, "transform_origin": [["pct": 0], ["pct": 0]]])
        v.pressed = true
        let first = try XCTUnwrap(v.layer.animation(forKey: "press") as? CABasicAnimation)
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 50.0, "y": 50.0, "w": 400.0, "h": 100.0]]))
        let resized = try XCTUnwrap(v.layer.animation(forKey: "press") as? CABasicAnimation)
        XCTAssertFalse(resized === first, "rebuilt about the new origin")
        XCTAssertEqual(resized.beginTime, first.beginTime, accuracy: 1e-9, "its progress kept")
        let from = CATransform3DGetAffineTransform(try XCTUnwrap(resized.fromValue as? CATransform3D))
        // A factor of 2 about the top left, 200 points left of the centre: it moves the centre 200 right.
        XCTAssertEqual(from.a, 2, accuracy: 1e-9)
        XCTAssertEqual(from.tx, 200, accuracy: 1e-9)
        v.rebind(99)
        XCTAssertNil(v.layer.animation(forKey: "press"), "the next node shows none of it")
        XCTAssertNil(v.press.easedAbout)
    }

    /// A release held for an unseen press goes for that press only: a newer
    /// press on the view (the next node's, after a rebind) waits for its own.
    func testAHeldReleaseIsForItsOwnPress() throws {
        let (_, v) = try fixture(style: ["press_scale": 0.5])
        v.pressed = true
        v.pressed = false
        XCTAssertTrue(v.press.releaseHeld)
        var newer = PressFeedback(from: 1, to: 0.5, start: CACurrentMediaTime() + 0.1)
        newer.releaseHeld = true
        v.press = newer
        RunLoop.main.run(until: Date(timeIntervalSinceNow: PressFeedback.duration + 0.04))
        XCTAssertEqual(v.press.to, 0.5, "the old release did not take the newer press")
        XCTAssertTrue(v.press.releaseHeld)
    }

    /// A box turned out of the screen's plane scales inside its rotation:
    /// the ease's scale about the origin, composed before the model, is the
    /// model at the shown factor, at every factor.
    func testAPressInSpaceEasesInsideItsRotation() throws {
        let (p, v) = try fixture(style: ["press_scale": 0.5, "rotate_axis": [1.0, 0.0, 0.0], "transform_origin": [["pct": 0], ["pct": 0]]])
        p.apply(wireBatch([["op": "present", "id": 1, "property": "rotate", "x": 60.0]]))
        let unpressed = v.layer.transform
        v.pressed = true
        let ease = try XCTUnwrap(v.layer.animation(forKey: "press") as? CABasicAnimation)
        let from = try XCTUnwrap(ease.fromValue as? CATransform3D)
        let shown = CATransform3DConcat(from, v.layer.transform)
        let pressed = v.layer.transform
        func entries(_ m: CATransform3D) -> [CGFloat] { [m.m11, m.m12, m.m13, m.m14, m.m21, m.m22, m.m23, m.m24, m.m31, m.m32, m.m33, m.m34, m.m41, m.m42, m.m43, m.m44] }
        for (a, b) in zip(entries(shown), entries(unpressed)) { XCTAssertEqual(a, b, accuracy: 1e-9, "touch-down shows the unpressed box") }
        // Part way: the scale at 0.75 of the target's, before the pressed
        // model, is the model pressed to 0.75.
        let k: CGFloat = 0.75 / 0.5, o = v.transformOriginPoint, d = CGPoint(x: o.x - v.bounds.midX, y: o.y - v.bounds.midY)
        let mid = CATransform3DConcat(CATransform3DMakeAffineTransform(CGAffineTransform(translationX: d.x, y: d.y).scaledBy(x: k, y: k).translatedBy(x: -d.x, y: -d.y)), pressed)
        let model = CATransform3DConcat(try XCTUnwrap(v.spaceTransform(origin: d, scale: CGPoint(x: 0.75, y: 0.75), list: .identity)), CATransform3DIdentity)
        for (a, b) in zip(entries(mid), entries(model)) { XCTAssertEqual(a, b, accuracy: 1e-9, "inside the rotation part way too") }
    }

    /// A view that flies shows the flight alone: a press, or a held
    /// release, puts no ease on it.
    func testAFlyingViewTakesNoPressEase() throws {
        let (_, v) = try fixture(style: ["press_scale": 0.5])
        v.flightLook = FlightLook(image: v.bounds)
        v.pressed = true
        XCTAssertNil(v.layer.animation(forKey: "press"))
        v.flightLook = nil
    }

    /// A flight begun from a box still easing back from its press starts
    /// where the box shows, not where its model already is.
    func testAFlightStartsFromThePressedBoxAsShown() throws {
        let (_, v) = try fixture(style: ["press_scale": 0.5])
        v.pressed = true
        // Pressed all the way in, as a press held past its ease is.
        v.press.start -= PressFeedback.duration
        // Core Animation's clock stopped at the release: the presentation
        // stays where the release's ease begins, the box as pressed.
        let layer = window.layer
        layer.timeOffset = layer.convertTime(CACurrentMediaTime(), from: nil)
        layer.speed = 0
        v.pressed = false
        XCTAssertEqual(v.convert(v.bounds, to: nil).width, 200, accuracy: 1e-6, "the model is unpressed at once")
        CATransaction.flush()
        XCTAssertEqual(Presenter.shownRect(v).width, 100, accuracy: 0.5, "the flight's source is the box as it shows")
    }

    /// D6: every transform turns about `transform-origin`.
    func testTheTransformTurnsAboutTheTransformOrigin() throws {
        let (p, v) = try fixture(style: ["transform_origin": [["pct": 0], ["pct": 0]]])
        p.apply(wireBatch([["op": "present", "id": 1, "property": "scale", "x": 0.5, "y": 0.5]]))
        XCTAssertEqual(v.frame, CGRect(x: 50, y: 50, width: 100, height: 50), "the top-left corner stays put")
        p.apply(wireBatch([["op": "present", "id": 1, "property": "rotate", "x": 90.0], ["op": "present", "id": 1, "property": "scale", "x": 1.0, "y": 1.0]]))
        XCTAssertEqual(v.frame.minX, -50, accuracy: 1e-9, "a quarter turn about it swings the box to its left")
        XCTAssertEqual(v.frame.minY, 50, accuracy: 1e-9)
        p.apply(wireBatch([["op": "style", "id": 1, "style": [:] as [String: Any]]]))
        XCTAssertEqual(v.frame.midX, 150, accuracy: 1e-9, "unset again: about the centre")
    }
}
#endif
