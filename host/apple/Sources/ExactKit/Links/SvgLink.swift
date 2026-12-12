// @ref LLP 1047.001 D10 — SVG is a family the composition selects: an
// `svg`'s scene, an SVG document an image or an icon draws, and the island
// and filter modules. The core reaches it only through what this file
// declares, and `ExactSvg.install()` sets its slots; without it no file reads
// as SVG, and a plan with an `svg` is refused at boot (`Unlinked("effects, svg")`).
// SVG's filters run on box effects' filter engine (`BoxFilterLink`), so the
// SVG product depends on that one, never the other way, and a composition
// that links SVG links it. Its elements' CSS animations play through the
// animations product's code (`CssAnimations`), which it links with it.
import CoreGraphics
import CoreText
import Foundation
import QuartzCore

/// Interactive metadata for a rendered SVG element in an `svg`'s scene (LLP 1055.000 D17).
package struct SvgInteractiveItem: Equatable {
    package let node: UInt32
    package let uid: Int
    package let authoredId: String?
    package let testId: String?
    package let label: String
    package let tabIndex: Int?
    package let pressable: Bool
    package let hearsFocus: Bool
    package let hearsBlur: Bool
    package let isText: Bool

    package init(
        node: UInt32,
        uid: Int,
        authoredId: String?,
        testId: String?,
        label: String,
        tabIndex: Int?,
        pressable: Bool,
        hearsFocus: Bool,
        hearsBlur: Bool,
        isText: Bool
    ) {
        self.node = node
        self.uid = uid
        self.authoredId = authoredId
        self.testId = testId
        self.label = label
        self.tabIndex = tabIndex
        self.pressable = pressable
        self.hearsFocus = hearsFocus
        self.hearsBlur = hearsBlur
        self.isText = isText
    }

    package var focusable: Bool { tabIndex != nil || hearsFocus || hearsBlur || pressable }
    package var tabOrder: Int { tabIndex ?? 0 }
    package var tabbable: Bool {
        if let tabIndex { return tabIndex >= 0 }
        return hearsFocus || hearsBlur || pressable
    }
    package var takesKeysOfItsOwn: Bool { hearsFocus || hearsBlur }
}

/// What the core asks of a presenter's SVG scenes. Without SVG the presenter
/// holds none, and a plan with an `svg` is refused before it boots (D5).
package protocol SvgScenes: AnyObject {
    /// The session's fonts for SVG text; nil where a face is not known
    /// answers the system font.
    func useFonts(_ session: @escaping (CGFloat, Int, Int, Bool) -> CTFont?)
    /// An `svg` op: `id`'s scene in `layer`.
    func scene(_ id: UInt32, _ payload: [String: Any], layer: CALayer?, dark: Bool, clock: Double?, limit: String?, tint: PlatformColor?)
    /// `id`'s scene at its view's content box.
    func place(_ id: UInt32, in box: CGRect)
    /// `id`'s view changed appearance.
    func reappear(_ id: UInt32, dark: Bool, clock: Double?, tint: PlatformColor?)
    /// The page zoom or the display's scale changed.
    func rescale(clock: Double?)
    /// The agent's clock moved.
    func seek(clock: Double?)
    /// The SVG element a press at `point` in `id`'s view goes to.
    func target(_ id: UInt32, at point: CGPoint) -> UInt32?
    /// One hit test of `id`'s SVG scene at `point` (in `id`'s view coordinates):
    /// innermost-first hoverable element ids and the hit element's computed CSS
    /// cursor keyword (nil when no element is hit).
    func pointerHit(_ id: UInt32, at point: CGPoint) -> (hover: [UInt32], cursor: String?)
    /// Whether any element in `id`'s scene declares `hover`.
    func hasHover(_ id: UInt32) -> Bool
    /// Whether element `element` is still a live hoverable element in `id`'s scene.
    func containsHover(_ id: UInt32, element: UInt32) -> Bool
    /// Whether any hit-testable element in `id`'s scene computes a cursor different from `rootCursor`.
    func hasShapeCursor(_ id: UInt32, rootCursor: String) -> Bool
    /// Whether `point` (in `id`'s view coordinates) hits any SVG element in `id`'s scene.
    func hits(_ id: UInt32, at point: CGPoint) -> Bool
    /// Painted extent of `id`'s scene in its host view's coordinates, or `nil` when empty.
    func paintedBounds(_ id: UInt32) -> CGRect?
    /// Whether any scene for which `pointFor(id)` returns a local point in `id`'s
    /// view carries an active or delayed hit-geometry Core Animation that can reach that point.
    func hitAnimationWatch(where pointFor: (UInt32) -> CGPoint?) -> HitAnimationWatch
    /// Whether `id`'s scene currently carries any presented hit-geometry Core Animation
    /// (running, paused, forwards-filled, or backwards-filled).
    func hasPresentedHitAnimation(_ id: UInt32) -> Bool
    /// Rendered, non-shadow interactive SVG elements in `id`'s scene in document order (LLP 1055.000 D17).
    func interactiveItems(_ id: UInt32) -> [SvgInteractiveItem]
    /// Transformed bounding box of rendered SVG element `node` in `id`'s host view coordinates.
    func itemBounds(_ id: UInt32, node: UInt32) -> CGRect?
    /// Transformed focus path of rendered SVG element `node` in `id`'s content-box coordinates.
    func itemFocusPath(_ id: UInt32, node: UInt32) -> CGPath?
    /// Show or hide the shape-following focus ring overlay for rendered SVG element `node` in `id`'s scene.
    func setFocusRing(_ id: UInt32, node: UInt32?, dark: Bool, accent: CGColor?)
    /// `id`'s view is gone.
    func forget(_ id: UInt32)
    /// Detaches `id`'s scene for row recycling (`NodePool`): animations stop and the root hides, keeping shapes warm.
    func park(_ id: UInt32) -> AnyObject?
    /// Re-attaches a parked scene under a recycled view's new `id`.
    func rebind(_ parked: AnyObject, as id: UInt32)
    /// Destroys a parked scene when its recycled row leaves the pool.
    func dropParked(_ parked: AnyObject)
    /// Every scene goes across a session restart, keeping the session's font resolver.
    func reset()
}

package extension SvgScenes {
    func pointerHit(_ id: UInt32, at point: CGPoint) -> (hover: [UInt32], cursor: String?) { ([], nil) }
    func hasHover(_ id: UInt32) -> Bool { false }
    func containsHover(_ id: UInt32, element: UInt32) -> Bool { false }
    func hasShapeCursor(_ id: UInt32, rootCursor: String) -> Bool { false }
    func hits(_ id: UInt32, at point: CGPoint) -> Bool { false }
    func paintedBounds(_ id: UInt32) -> CGRect? { nil }
    func hitAnimationWatch(where pointFor: (UInt32) -> CGPoint?) -> HitAnimationWatch { .idle }
    func hasPresentedHitAnimation(_ id: UInt32) -> Bool { false }
    func interactiveItems(_ id: UInt32) -> [SvgInteractiveItem] { [] }
    func itemBounds(_ id: UInt32, node: UInt32) -> CGRect? { nil }
    func itemFocusPath(_ id: UInt32, node: UInt32) -> CGPath? { nil }
    func setFocusRing(_ id: UInt32, node: UInt32?, dark: Bool, accent: CGColor?) {}
    func park(_ id: UInt32) -> AnyObject? { forget(id); return nil }
    func rebind(_ parked: AnyObject, as id: UInt32) {}
    func dropParked(_ parked: AnyObject) {}
}

/// What the core asks of SVG documents: an `image`'s file or an icon's.
/// Without SVG, no file reads as one. Raster workers and the icon queue call
/// it concurrently, off the main thread, so an implementation keeps no
/// mutable state; a scene with text is drawn on the main thread, which the
/// caller arranges.
package protocol SvgDocuments: AnyObject {
    /// The natural size of the SVG document `prefix` starts, or nil when it
    /// is not one.
    func size(prefix: Data) -> CGSize?
    /// `bytes` resolved at `width` × `height` CSS pixels: the scene's JSON
    /// and its flags (1: it has text; 2: the JSON is the refusal's message),
    /// or nil when no scene was made.
    func scene(_ bytes: Data, width: Double, height: Double) -> (json: Data, flags: UInt32)?
    /// A scene's elements drawn into `width` × `height` pixels at `scale`,
    /// flipped, not dark. `fonts` is `.none` for the system font, and
    /// otherwise the document's font stacks (its `fonts` value, which may be
    /// absent).
    func draw(_ elements: [Any], rect: CGRect, width: Int, height: Int, scale: CGFloat, transform: CGAffineTransform, fonts: Any??) -> CGContext?
}

/// The slots are set before any session is made, and read from any thread.
package enum SvgLink {
    /// A presenter's scenes.
    package static var make: (() -> any SvgScenes)?
    /// SVG documents.
    package static var documents: (any SvgDocuments)?
    /// An `svg` op's scene prepared on the owner as the batch is decoded.
    package static var prepare: ((inout [String: Any]) -> Void)?
    /// A plan that can show an island (bit 1) or a filter (bit 2) opens their
    /// modules off the main thread before its first draw needs them.
    package static var prewarm: ((UInt8) -> Void)?
    /// How many SVG pictures are still drawing, which a settle waits for.
    package static var drawing: (() -> Int)?
    /// On the main thread: wait at most the interval for those pictures to
    /// show.
    package static var waitForDrawing: ((TimeInterval) -> Void)?
    /// A scene's root layer's name, by which its node re-asks its range
    /// (LLP 1100 D8).
    package static let rootName = "exact-svg"
}

/// Scheduling state for hit-geometry Core Animations affecting a resting pointer.
package enum HitAnimationWatch: Equatable {
    /// No hit-geometry animation can affect the pointer now or later.
    case idle
    /// At least one hit-geometry animation is active now; follow on display frames.
    case active
    /// No animation is active yet, but the earliest reachable delayed animation
    /// starts in `after` wall-clock seconds (`after > 0`).
    case wake(after: TimeInterval)

    package mutating func merge(_ other: HitAnimationWatch) {
        switch (self, other) {
        case (.active, _), (_, .active):
            self = .active
        case (.idle, let w), (let w, .idle):
            self = w
        case (.wake(let a), .wake(let b)):
            self = .wake(after: min(a, b))
        }
    }
}

/// One reusable main-queue one-shot timer for delayed hit-animation wakes.
/// Rescheduling updates the single timer source in place instead of queuing
/// canceled `asyncAfter` items that Dispatch retains until their deadline.
package final class WakeTimer {
    private var source: DispatchSourceTimer?
    private var armed = false
    private var action: (() -> Void)?

    package init() {}

    package var isPending: Bool { armed }
    package var timerIdentity: AnyObject? { source }

    package func schedule(after delay: TimeInterval, _ action: @escaping () -> Void) {
        self.action = action
        armed = true
        let timer = source ?? {
            let t = DispatchSource.makeTimerSource(queue: .main)
            t.setEventHandler { [weak self] in
                guard let self, self.armed else { return }
                self.armed = false
                let run = self.action
                self.action = nil
                run?()
            }
            t.resume()
            source = t
            return t
        }()
        timer.schedule(deadline: .now() + max(0.001, delay), repeating: .never)
    }

    package func cancel() {
        guard armed else { return }
        armed = false
        action = nil
        source?.schedule(deadline: .distantFuture)
    }

    package func fireNow() {
        guard armed else { return }
        armed = false
        let run = action
        action = nil
        source?.schedule(deadline: .distantFuture)
        run?()
    }

    deinit {
        source?.cancel()
    }
}

package extension CALayer {
    private static let animationSettleGrace: CFTimeInterval = 0.05
    private static let animationWakeLead: TimeInterval = 0.016

    static func isHitAnimationKey(_ keyPath: String) -> Bool {
        keyPath.hasPrefix("transform") || keyPath.hasPrefix("position") || keyPath.hasPrefix("bounds")
            || keyPath == "path" || keyPath == "r" || keyPath == "lineWidth"
            || keyPath == "lineDashPhase" || keyPath == "hidden"
    }

    static func animatesHitGeometry(_ anim: CAAnimation) -> Bool {
        if let prop = anim as? CAPropertyAnimation {
            return prop.keyPath.map(isHitAnimationKey) ?? false
        }
        if let group = anim as? CAAnimationGroup {
            return group.animations?.contains(where: animatesHitGeometry) ?? false
        }
        return false
    }

    private func effectiveSpeed() -> Double {
        var rate = Double(speed)
        var cur = superlayer
        while let parent = cur {
            if rate == 0 { return 0 }
            rate *= Double(parent.speed)
            cur = parent.superlayer
        }
        return rate
    }

    private static func animationEnd(_ anim: CAAnimation) -> CFTimeInterval? {
        if anim.repeatCount == .infinity || anim.repeatDuration == .infinity { return .infinity }
        guard anim.beginTime != 0 else { return nil }
        let base = anim.duration > 0 ? anim.duration : 0.25
        let reps = anim.repeatCount > 0 ? Double(anim.repeatCount) : 1.0
        let span = anim.repeatDuration > 0 ? anim.repeatDuration : base * reps
        let total = (anim.autoreverses ? span * 2 : span) / Double(abs(anim.speed))
        return anim.beginTime + total
    }

    /// Whether `anim` on `self` is active now, starts after a delay, or is idle at `now`.
    func hitAnimationTiming(_ anim: CAAnimation, at now: CFTimeInterval, speed rate: Double) -> HitAnimationWatch {
        guard rate > 0, anim.speed != 0 else { return .idle }
        if anim.repeatCount == .infinity || anim.repeatDuration == .infinity {
            if anim.beginTime != 0, now < anim.beginTime {
                let wallDelay = (anim.beginTime - now) / rate
                return wallDelay <= Self.animationWakeLead ? .active : .wake(after: wallDelay)
            }
            return .active
        }
        if anim.beginTime == 0 { return anim.isRemovedOnCompletion ? .active : .idle }
        if now < anim.beginTime {
            let wallDelay = (anim.beginTime - now) / rate
            return wallDelay <= Self.animationWakeLead ? .active : .wake(after: wallDelay)
        }
        guard let end = Self.animationEnd(anim) else { return .idle }
        // Keep one frame past nominal completion so the settled presentation frame is hit-tested.
        return now < end + Self.animationSettleGrace ? .active : .idle
    }

    /// Whether `anim` on `self` currently affects `presentation()` at `now`.
    func isAnimationPresented(_ anim: CAAnimation, at now: CFTimeInterval) -> Bool {
        guard Self.animatesHitGeometry(anim) else { return false }
        if anim.speed == 0 { return true }
        if anim.beginTime == 0 {
            if anim.repeatCount == .infinity || anim.repeatDuration == .infinity || anim.isRemovedOnCompletion || speed == 0 {
                return true
            }
            return anim.fillMode == .forwards || anim.fillMode == .both
        }
        if now < anim.beginTime {
            return anim.fillMode == .backwards || anim.fillMode == .both
        }
        guard let end = Self.animationEnd(anim) else { return false }
        if now < end { return true }
        return anim.fillMode == .forwards || anim.fillMode == .both
    }

    /// Split hit-geometry Core Animations on `self` into currently active and delayed-start entries.
    func splitHitAnimations() -> (active: [CAAnimation], upcoming: [(animation: CAAnimation, delay: TimeInterval)]) {
        let rate = effectiveSpeed()
        guard rate > 0, let keys = animationKeys(), !keys.isEmpty else { return ([], []) }
        let now = convertTime(CACurrentMediaTime(), from: nil)
        var active: [CAAnimation] = []
        var upcoming: [(animation: CAAnimation, delay: TimeInterval)] = []
        for key in keys {
            guard let anim = animation(forKey: key), Self.animatesHitGeometry(anim) else { continue }
            switch hitAnimationTiming(anim, at: now, speed: rate) {
            case .idle: break
            case .active: active.append(anim)
            case .wake(let delay): upcoming.append((anim, delay))
            }
        }
        return (active, upcoming)
    }

    /// Active (running or settling) hit-geometry Core Animations attached to `self`.
    func activeHitAnimations() -> [CAAnimation] { splitHitAnimations().active }

    /// Hit-geometry Core Animations on `self` currently affecting presentation
    /// (running, paused, backwards-filled before start, or forwards-filled after end).
    func presentedHitAnimations() -> [CAAnimation] {
        guard let keys = animationKeys(), !keys.isEmpty else { return [] }
        let now = convertTime(CACurrentMediaTime(), from: nil)
        var out: [CAAnimation] = []
        for key in keys {
            guard let anim = animation(forKey: key), isAnimationPresented(anim, at: now) else { continue }
            out.append(anim)
        }
        return out
    }

    /// Scheduling state across all hit-geometry Core Animations attached directly to `self`.
    var hitAnimationWatch: HitAnimationWatch {
        let (active, upcoming) = splitHitAnimations()
        if !active.isEmpty { return .active }
        if let earliest = upcoming.map(\.delay).min() { return .wake(after: earliest) }
        return .idle
    }

    /// Whether `self` carries any hit-geometry Core Animation currently affecting `presentation()`.
    var hasHitAnimation: Bool { !presentedHitAnimations().isEmpty }

    var hasActiveHitAnimation: Bool { !activeHitAnimations().isEmpty }
}
