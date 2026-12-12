// A press's timing on UIKit and AppKit (LLP 1061 D7 "Timing"). The node's
// style says who times each property a press moves at each edge
// (`press_timing`, host/apple/src/press.rs): a written `transition` item, the
// platform (D2's ease, `PressFeedback.duration`), or nothing, when the written
// list leaves the property out and it lands at once. An item's track comes
// from `exact_press_track`, a pure call that never waits on the runtime, which
// reverses a track an edge interrupts as CSS Transitions 1 §3.1 says and keeps
// a spring's velocity; the track is kept for the next edge to reverse from.
// The platform's ease after an authored track goes the same way, as D2's item.
import CExact
import ExactCore
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// What a press moves, in the order a style's `press_timing` lists them.
package enum PressProperty: Int {
    case backgroundColor, color, opacity, translate, scale
}

/// How a press edge moves one property.
package enum PressEdgeTiming: Equatable {
    /// The written `transition` that governs the edge leaves it out.
    case atOnce
    /// No `transition` is written for the edge: the platform's.
    case platform
    /// The written item that times it, as the style carries it.
    case authored([Double])

    /// What `style` says for `property` going in (`down`) or coming back; the
    /// platform's where it says nothing (neither list is written).
    package static func of(_ style: NodeStyle, _ property: PressProperty, down: Bool) -> PressEdgeTiming {
        of(style["press_timing"], property, down: down)
    }

    /// What a style's `press_timing` value says, as `of(_:_:down:)`.
    package static func of(_ timing: BatchValue?, _ property: PressProperty, down: Bool) -> PressEdgeTiming {
        guard let edges = timing?.array, edges.count == 2,
              let entries = edges[down ? 0 : 1].array, entries.count == 5 else { return .platform }
        switch entries[property.rawValue] {
        case .number(0): return .atOnce
        case .array(let item):
            let numbers = item.compactMap(\.number)
            assert(numbers.count == item.count, "an item is numbers (host/apple/src/press.rs `encode`)")
            return .authored(numbers)
        default: return .platform
        }
    }

    /// Whether one cross-fade plays it as written: nothing, the platform's,
    /// or an item on a cubic Bézier, not `steps()`, `linear()` or a spring.
    var fades: Bool {
        guard case .authored(let item) = self else { return true }
        return item.count > 2 && item[2] == 0
    }

    /// D2's ease as an item (`encode` in host/apple/src/press.rs), for the
    /// platform's timing where it takes over from an authored track.
    static let platformItem: [Double] = [PressFeedback.duration, 0, 0, 0.16, 1, 0.3, 1]
}

/// How an authored press property moves after its edge, in its own units
/// from its progress (0 `rest`, 1 `pressed`), and the Rust track the next
/// edge interrupts, freed with it.
package final class PressCurve {
    /// Seconds from the edge until it starts moving (negative: partway at the edge).
    let delay: CFTimeInterval
    /// Seconds from there to its end.
    let duration: CFTimeInterval
    let shape: Shape
    let rest: CGFloat, pressed: CGFloat
    /// Nil for `still`.
    fileprivate let track: UnsafeMutableRawPointer?

    enum Shape {
        /// From progress `from`, which shows through a delay, to `to` on one cubic Bézier.
        case bezier(from: Double, to: Double, x1: Double, y1: Double, x2: Double, y2: Double)
        /// Seconds from the edge, ascending from 0 to the end, and the
        /// progress at each, straight between; two at one time are a jump,
        /// the later what shows from then on.
        case keyframes(times: [Double], values: [Double])
    }

    /// Landed at once: nothing moves after the edge.
    static var still: PressCurve { PressCurve(delay: 0, duration: 0, shape: .keyframes(times: [], values: []), rest: 0, pressed: 0, track: nil) }

    private init(delay: CFTimeInterval, duration: CFTimeInterval, shape: Shape, rest: CGFloat, pressed: CGFloat,
                 track: UnsafeMutableRawPointer?) {
        (self.delay, self.duration, self.shape, self.rest, self.pressed, self.track) = (delay, duration, shape, rest, pressed, track)
    }

    /// The track `exact_press_track` made between `rest` and `pressed`.
    fileprivate convenience init(_ how: ExactPressTrack, track: UnsafeMutableRawPointer, rest: CGFloat, pressed: CGFloat) {
        precondition(how.duration >= 0 && how.delay.isFinite && how.delay + how.duration > 0, "a track ends after its edge")
        guard how.keyframes > 0 else {
            let (x1, y1, x2, y2) = how.bezier
            self.init(delay: how.delay, duration: how.duration, shape: .bezier(from: how.from, to: how.to, x1: x1, y1: y1, x2: x2, y2: y2),
                      rest: rest, pressed: pressed, track: track)
            return
        }
        let count = Int(how.keyframes)
        precondition(count >= 2, "keyframes run from the edge to its end")
        var times = [Double](repeating: 0, count: count), values = times
        times.withUnsafeMutableBufferPointer { t in
            values.withUnsafeMutableBufferPointer { exact_press_track_keyframes(track, t.baseAddress, $0.baseAddress, count) }
        }
        precondition(times[0] == 0 && zip(times, times.dropFirst()).allSatisfy { $0 <= $1 }, "keyframes ascend from the edge")
        precondition(abs(times[count - 1] - (how.delay + how.duration)) < 1e-9, "the last keyframe is the end")
        self.init(delay: how.delay, duration: how.duration, shape: .keyframes(times: times, values: values), rest: rest, pressed: pressed,
                  track: track)
    }
    deinit { exact_press_track_free(track) }

    /// Whether anything moves after its edge.
    var moves: Bool { track != nil }
    /// Seconds from the edge until it ends.
    var end: CFTimeInterval { delay + duration }

    /// Its progress `elapsed` seconds after its edge, past either end while
    /// a curve overshoots.
    func progress(_ elapsed: CFTimeInterval) -> Double {
        precondition(moves, "a landed press has no progress of its own")
        switch shape {
        case let .bezier(from, to, x1, y1, x2, y2):
            let moved = elapsed - delay
            if moved <= 0 { return from }
            if moved >= duration { return to }
            return from + (to - from) * PressFeedback.ease(moved / duration, x1, y1, x2, y2)
        case let .keyframes(times, values):
            // The last keyframe at or before `elapsed`: past a jump, the later.
            let next = times.partitioningIndex { $0 > elapsed }
            guard next > 0 else { return values[0] }
            guard next < times.count else { return values[times.count - 1] }
            let (a, b) = (next - 1, next)
            return values[a] + (values[b] - values[a]) * (elapsed - times[a]) / (times[b] - times[a])
        }
    }

    /// Progress `p` in the property's units.
    func value(_ p: Double) -> CGFloat { rest + (pressed - rest) * CGFloat(p) }
}

private extension Array where Element == Double {
    /// The first index whose element meets `isAfter`, which holds of a
    /// suffix: a binary search.
    func partitioningIndex(where isAfter: (Double) -> Bool) -> Int {
        var (low, high) = (0, count)
        while low < high {
            let mid = (low + high) / 2
            if isAfter(self[mid]) { high = mid } else { low = mid + 1 }
        }
        return low
    }
}

extension PressFeedback {
    /// Re-aim toward `target` (`rest` or `pressed`, what shows at progress 0
    /// and 1) as `timing` says: on the platform's ease, at once, or on an
    /// authored item's track from what shows, reversing the authored track
    /// it interrupts. `distance` is how far one unit of progress moves
    /// `property`, which a spring settles against.
    mutating func aim(_ target: CGFloat, at t: CFTimeInterval, timing: PressEdgeTiming, property: PressProperty,
                      rest: CGFloat, pressed: CGFloat, distance: Double) {
        precondition(target == rest || target == pressed, "a press edge goes to rest or pressed")
        guard target != to else { return }
        var timing = timing
        if timing == .platform {
            // Its ease reverses an authored track as that track's own release would (CSS Transitions 1 §3.1).
            guard curve?.moves == true else { aim(target, at: t); return }
            timing = .authored(PressEdgeTiming.platformItem)
        }
        let span = pressed - rest
        var how = ExactPressTrack()
        if case .authored(let item) = timing, span != 0,
           let track = item.withUnsafeBufferPointer({
               exact_press_track(UInt32(property.rawValue), $0.baseAddress, $0.count, curve?.track.map(UnsafeRawPointer.init),
                                 Double((factor(at: t) - rest) / span), target == pressed ? 1 : 0, t, distance, &how)
           }) {
            curve = PressCurve(how, track: track, rest: rest, pressed: pressed)
        } else {
            curve = .still
        }
        to = target
        start = t
        from = factor(at: t)
    }

    /// When it ends, on the host's clock.
    var settles: CFTimeInterval { start + (curve?.end ?? Self.duration) }
    /// Whether it moves after its edge: its ends differ, or an authored
    /// track passes between ends that meet.
    var moves: Bool { from != to || curve?.moves == true }

    /// The shortest motion played, a millisecond.
    static let shortest: CFTimeInterval = 0.001

    /// Its motion from its edge to its end as one Core Animation on
    /// `keyPath`, `value` making the layer's value from the property's: a
    /// cubic from where it starts (held through a delay by a backwards fill),
    /// keyframes from the edge, or the platform's ease.
    func animation(_ keyPath: String, on layer: CALayer, _ value: (CGFloat) -> Any) -> CAPropertyAnimation {
        precondition(curve?.moves != false, "a landed press has no motion")
        if let curve, case var .keyframes(times, values) = curve.shape {
            // Core Animation shows a jump at the very end as the keyframe
            // before it once the animation ends: hold the later a moment more.
            if times[times.count - 1] == times[times.count - 2] {
                times.append(times[times.count - 1] + Self.shortest)
                values.append(values[values.count - 1])
            }
            let total = times[times.count - 1]
            let keys = CAKeyframeAnimation(keyPath: keyPath)
            keys.values = values.map { value(curve.value($0)) }
            keys.keyTimes = times.map { NSNumber(value: $0 / total) }
            keys.calculationMode = .linear
            keys.beginTime = layer.convertTime(start, from: nil)
            keys.duration = max(total, Self.shortest)
            return keys
        }
        let basic = CABasicAnimation(keyPath: keyPath)
        if let curve, case let .bezier(p0, p1, _, _, _, _) = curve.shape {
            (basic.fromValue, basic.toValue) = (value(curve.value(p0)), value(curve.value(p1)))
        } else {
            (basic.fromValue, basic.toValue) = (value(from), value(to))
        }
        basic.timingFunction = timingFunction
        basic.beginTime = layer.convertTime(start + (curve?.delay ?? 0), from: nil)
        // Core Animation drops an animation a few microseconds long, and
        // takes a duration of 0 as a quarter second.
        basic.duration = max(curve?.duration ?? Self.duration, Self.shortest)
        return basic
    }

    /// Its curve as Core Animation's, where it is one cubic (the platform's
    /// included), for an animation that can play only one.
    var timingFunction: CAMediaTimingFunction? {
        switch curve?.shape {
        case nil: Self.timing
        case let .bezier(_, _, x1, y1, x2, y2)?: CAMediaTimingFunction(controlPoints: Float(x1), Float(y1), Float(x2), Float(y2))
        case .keyframes?: nil
        }
    }
}
