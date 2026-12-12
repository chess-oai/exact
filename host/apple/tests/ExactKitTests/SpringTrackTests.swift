import QuartzCore
import XCTest
@testable import ExactAnimations
@testable import ExactKit

/// A spring transition's spec names the spring (`sp`), and the presenter
/// samples it with the engine's own spring: one track for every box a commit
/// moves by one distance at one speed (LLP 1055.001 §3).
final class SpringTrackTests: XCTestCase {
    private func move(_ id: String, frames: Int = 120) -> [String: Any] {
        ["id": id, "k": "transform.translation.x", "s": 0.0, "dl": 0.0, "d": Double(frames - 1) / 240, "n": 1.0,
         "sp": [300.0, 20.0, 1.0, -40.0, 600.0, 0.0], "f": Double(frames), "fill": 2.0, "h": NSNull(), "add": 1.0]
    }

    func testASpringIsItsOffsetsAddedToItsTargetOnEvenlySpacedKeyframes() throws {
        var spec = move("grow", frames: 5)
        spec["k"] = "transform.scale.x"; spec["sp"] = [300.0, 20.0, 1.0, 0.5, 0.0, 1.0]; spec["add"] = 0.0
        let grow = try XCTUnwrap(CssAnimation(spec))
        let values = try XCTUnwrap(grow.values as? [NSNumber]).map(\.doubleValue)
        XCTAssertEqual(values.count, 5)
        XCTAssertEqual(values.first, 1.5, "its target and its offset at release")
        XCTAssertEqual(values.last, 1, "its target")
        XCTAssertTrue(zip(values, values.dropFirst()).allSatisfy { $0 > $1 }, "\(values)")
        XCTAssertEqual(grow.keyTimes.map(\.doubleValue), [0, 0.25, 0.5, 0.75, 1])
        XCTAssertNil(grow.timing)
        let played = try XCTUnwrap(CssAnimations.make(grow, layer: CALayer(), clock: nil) as? CAKeyframeAnimation)
        XCTAssertFalse(played.isAdditive)
    }

    func testBoxesMovedByOneDistanceAtOneSpeedShareOneTrack() throws {
        let first = try XCTUnwrap(CssAnimation(move("a"))), second = try XCTUnwrap(CssAnimation(move("b")))
        XCTAssertTrue(first.values === second.values)
        let values = try XCTUnwrap(first.values as? [NSNumber]).map(\.doubleValue)
        XCTAssertEqual(values.first, -40)
        XCTAssertGreaterThan(values[1], -40, "released toward its target")
        XCTAssertEqual(values.last, 0)
        let played = try XCTUnwrap(CssAnimations.make(first, layer: CALayer(), clock: nil) as? CAKeyframeAnimation)
        XCTAssertTrue(played.isAdditive)
    }
}
