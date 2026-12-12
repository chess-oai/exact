// @ref LLP 1055.000 D17 — conservative animated hit-geometry bounds for SVG scenes
// so resting-pointer display links and frame clocks wake only when an active Core
// Animation can reach the pointer's coordinates.
import CoreGraphics
import Foundation
import QuartzCore
import ExactKit

extension SvgScene {
    private static let maxReachParts = 64

    private enum ReachMode {
        case activeOnly
        case activeAndUpcoming
        case presented
    }

    private enum HitReach {
        case none
        case bounded(union: CGRect, parts: [CGRect])
        case unbounded

        var isNone: Bool {
            if case .none = self { return true }
            return false
        }

        func collapsedToUnion() -> HitReach {
            switch self {
            case .bounded(let u, _): return .bounded(union: u, parts: [u])
            default: return self
            }
        }

        static func single(_ rect: CGRect) -> HitReach {
            validRect(rect) ? .bounded(union: rect, parts: [rect]) : .none
        }

        mutating func formUnion(_ other: HitReach) {
            switch (self, other) {
            case (_, .none): break
            case (.none, _): self = other
            case (.unbounded, _), (_, .unbounded): self = .unbounded
            case (.bounded(let uA, var pA), .bounded(let uB, let pB)):
                let u = uA.union(uB)
                if pA.count + pB.count <= maxReachParts {
                    pA.append(contentsOf: pB)
                    self = .bounded(union: u, parts: pA)
                } else {
                    self = .bounded(union: u, parts: [u])
                }
            }
        }

        func clipped(to clip: CGRect) -> HitReach {
            switch self {
            case .none: return .none
            case .unbounded: return validRect(clip) ? .bounded(union: clip, parts: [clip]) : .none
            case .bounded(let union, let parts):
                guard !clip.isNull, !clip.isEmpty, union.intersects(clip) else { return .none }
                var nextUnion = CGRect.null
                var nextParts: [CGRect] = []
                nextParts.reserveCapacity(parts.count)
                for part in parts {
                    let r = part.intersection(clip)
                    if validRect(r) {
                        nextUnion = nextUnion.union(r)
                        nextParts.append(r)
                    }
                }
                return nextParts.isEmpty ? .none : .bounded(union: nextUnion, parts: nextParts)
            }
        }

        func contains(_ p: CGPoint) -> Bool {
            switch self {
            case .none: return false
            case .unbounded: return true
            case .bounded(let union, let parts):
                guard union.contains(p) else { return false }
                return parts.contains { $0.contains(p) }
            }
        }
    }

    /// Whether any hit-testable element in this scene carries an active Core Animation
    /// whose reachable animated bounds contain `hostPoint` (in `root.superlayer`'s coordinates).
    func hasActiveHitAnimation(at hostPoint: CGPoint) -> Bool {
        hitAnimationWatch(at: hostPoint) == .active
    }

    /// Scheduling state for hit-geometry Core Animations in this scene that can reach
    /// `hostPoint` (in `root.superlayer`'s coordinates): `.active` when one is running now,
    /// `.wake(after:)` for the earliest delayed animation that can reach it, else `.idle`.
    func hitAnimationWatch(at hostPoint: CGPoint) -> HitAnimationWatch {
        let (rootActive, rootUpcoming) = root.splitHitAnimations()
        let shownRoot = root.hasHitAnimation ? (root.presentation() ?? root) : root
        guard (!root.isHidden || !shownRoot.isHidden || !rootActive.isEmpty || !rootUpcoming.isEmpty),
              let host = root.superlayer else { return .idle }
        let p = SvgScene.convert(hostPoint, from: host, to: root)
        if let clipped, !clipped.contains(p) { return .idle }
        return subtreeHitAnimationWatch(root, at: p, ancestorWatch: .idle)
    }

    /// Whether any animated or forwards-filled/paused hit-testable element in this scene
    /// reaches outside `sceneBox` (for dynamic overflow cursor resolution on macOS).
    func hasAnimatedHitOverflow() -> Bool {
        switch animatedOverflowReach() {
        case .none: return false
        case .unbounded: return true
        case .bounded(let union, _):
            return union.minX < sceneBox.minX || union.minY < sceneBox.minY
                || union.maxX > sceneBox.maxX || union.maxY > sceneBox.maxY
        }
    }

    /// Conservative finite extent of animated or forwards-filled/paused hit-testable elements
    /// in `root`'s coordinates, or `nil` when empty or unbounded.
    func animatedHitExtent() -> CGRect? {
        guard case .bounded(let union, _) = animatedOverflowReach() else { return nil }
        let clippedUnion = clipped.map { union.intersection($0) } ?? union
        return Self.validRect(clippedUnion) && !clippedUnion.isEmpty ? clippedUnion : nil
    }

    private func animatedOverflowReach() -> HitReach {
        let presented = root.presentedHitAnimations()
        let shownRoot = root.hasHitAnimation ? (root.presentation() ?? root) : root
        guard !root.isHidden || !shownRoot.isHidden || !presented.isEmpty else { return .none }
        var unused: TimeInterval?
        return hitReach(of: root, animations: presented, includeStatic: false, mode: .presented, earliestDelay: &unused)
    }

    static func convertRect(_ rect: CGRect, from: CALayer, to: CALayer) -> CGRect {
        if (from.hasHitAnimation || to.hasHitAnimation),
           let fp = from.presentation(), let tp = to.presentation() {
            return tp.convert(rect, from: fp)
        }
        return to.convert(rect, from: from)
    }

    private static func hasSpatialAnimation(_ animations: [CAAnimation]) -> Bool {
        flattenProperties(animations).contains { p in
            guard let k = p.0.keyPath else { return true }
            return k.hasPrefix("transform") || k.hasPrefix("position") || k.hasPrefix("bounds")
        }
    }

    private static func maskHitAnimationWatch(_ mask: CALayer, ignoring island: CALayer?) -> HitAnimationWatch {
        if mask === island { return .idle }
        var watch = mask.hitAnimationWatch
        if watch == .active { return .active }
        if let inner = mask.mask {
            watch.merge(maskHitAnimationWatch(inner, ignoring: island))
            if watch == .active { return .active }
        }
        for sub in mask.sublayers ?? [] {
            watch.merge(sub.hitAnimationWatch)
            if watch == .active { return .active }
        }
        return watch
    }

    private static func maskHasPresentedHitAnimation(_ mask: CALayer, ignoring island: CALayer?) -> Bool {
        if mask === island { return false }
        if !mask.presentedHitAnimations().isEmpty { return true }
        if let inner = mask.mask, maskHasPresentedHitAnimation(inner, ignoring: island) { return true }
        for sub in mask.sublayers ?? [] {
            if !sub.presentedHitAnimations().isEmpty { return true }
        }
        return false
    }

    /// Conservative bounding box of a static clip-path mask in `target`'s coordinates.
    /// Returns `nil` when the mask does not restrict hits (mask island or unsupported sublayer),
    /// and `.null` when an empty clip-path excludes all geometry.
    private static func staticMaskBounds(_ mask: CALayer, in target: CALayer, ignoring island: CALayer?) -> CGRect? {
        if mask === island { return nil }
        var union = CGRect.null
        for sub in mask.sublayers ?? [] {
            guard let s = sub as? CAShapeLayer else { return nil }
            let drawn = sub.hasHitAnimation ? ((sub.presentation() as? CAShapeLayer) ?? s) : s
            if let path = drawn.path, !path.isEmpty {
                let box = convertRect(path.boundingBoxOfPath, from: sub, to: mask)
                if validRect(box) { union = union.union(box) }
            }
        }
        var result = union
        if let inner = mask.mask, let innerBox = staticMaskBounds(inner, in: mask, ignoring: island) {
            result = result.isNull || innerBox.isNull ? .null : result.intersection(innerBox)
        }
        guard !result.isNull, !result.isEmpty else { return .null }
        let mapped = convertRect(result, from: mask, to: target)
        return validRect(mapped) ? mapped : .null
    }

    /// Top-down test at `p` (in `layer`'s current coordinates): rejects static ancestor clips
    /// and tests each animated subtree independently so disjoint shapes never merge across empty gaps.
    private func subtreeHitAnimationWatch(_ layer: CALayer, at p: CGPoint, ancestorWatch: HitAnimationWatch) -> HitAnimationWatch {
        let (active, upcoming) = layer.splitHitAnimations()
        let shown = layer.hasHitAnimation ? (layer.presentation() ?? layer) : layer
        if layer.isHidden && shown.isHidden && active.isEmpty && upcoming.isEmpty { return .idle }
        let oid = ObjectIdentifier(layer)
        let mine = node[oid]
        if let mine, passes.contains(mine.uid) { return .idle }
        let island = mine.flatMap { islands[$0.uid]?.layer }
        var maskWatch: HitAnimationWatch = .idle
        if let mask = layer.mask {
            maskWatch = Self.maskHitAnimationWatch(mask, ignoring: island)
            if maskWatch == .idle,
               !SvgScene.covers(mask, SvgScene.convert(p, from: layer, to: mask), ignoring: island) {
                return .idle
            }
        }
        let upcomingAnims = upcoming.map(\.animation)
        if layer.masksToBounds, shown.masksToBounds,
           !Self.animatesBounds(active), !Self.animatesBounds(upcomingAnims) {
            if !shown.bounds.contains(p) { return .idle }
        }
        let ownWatch: HitAnimationWatch = !active.isEmpty
            ? .active
            : (upcoming.map(\.delay).min().map { .wake(after: $0) } ?? .idle)
        var gather = ancestorWatch
        gather.merge(ownWatch)
        gather.merge(maskWatch)
        if let mine, let content = filterShapes[mine.uid] ?? shadows[mine.uid]?.cast {
            return childHitAnimationWatch(content, in: layer, at: p, ancestorWatch: gather)
        }
        var result: HitAnimationWatch = .idle
        if gather != .idle, let shape = layer as? CAShapeLayer, let mine, let paint = painted[mine.uid] {
            if gather == .active {
                if Self.shapeHitReach(shape, paint: paint, animations: active).contains(p) { return .active }
                if let earliest = upcoming.map(\.delay).min(),
                   Self.shapeHitReach(shape, paint: paint, animations: active + upcomingAnims).contains(p) {
                    result.merge(.wake(after: earliest))
                }
            } else if Self.shapeHitReach(shape, paint: paint, animations: active + upcomingAnims).contains(p) {
                result.merge(gather)
            }
        }
        if gather != .idle, let run = textRuns[oid], !run.passes, !run.cells.isEmpty, run.cells.contains(p) {
            result.merge(gather)
            if result == .active { return .active }
        }
        for sub in layer.sublayers ?? [] where sub !== layer.mask {
            result.merge(childHitAnimationWatch(sub, in: layer, at: p, ancestorWatch: gather))
            if result == .active { return .active }
        }
        if let mine, groupBounds.contains(mine.uid) {
            var unused: TimeInterval?
            let hasActiveDescendant = gather == .active
                || !hitReach(of: layer, animations: active, includeStatic: false, mode: .activeOnly, earliestDelay: &unused, includePasses: true).isNone
            if hasActiveDescendant {
                let box = hitReach(of: layer, animations: active, includeStatic: true, mode: .activeOnly, earliestDelay: &unused, includePasses: true)
                if box.collapsedToUnion().contains(p) { return .active }
            }
            var earliest: TimeInterval? = nil
            if case .wake(let d) = gather { earliest = d }
            let box = hitReach(of: layer, animations: active + upcomingAnims, includeStatic: true, mode: .activeAndUpcoming, earliestDelay: &earliest, includePasses: true)
            if let earliest, box.collapsedToUnion().contains(p) {
                result.merge(.wake(after: earliest))
            }
        }
        return result
    }

    private static func mapReachToParent(_ reach: HitReach, from sub: CALayer, to parent: CALayer, animations: [CAAnimation]) -> HitReach {
        let mapped = mapReachToSuperlayer(reach, from: sub, animations: animations)
        if sub.superlayer === parent { return mapped }
        if let sup = sub.superlayer { return convertReach(mapped, from: sup, to: parent) }
        return convertReach(mapped, from: sub, to: parent)
    }

    private func childHitAnimationWatch(_ sub: CALayer, in parent: CALayer, at pInParent: CGPoint, ancestorWatch: HitAnimationWatch) -> HitAnimationWatch {
        let (subActive, subUpcoming) = sub.splitHitAnimations()
        let activeSpatial = Self.hasSpatialAnimation(subActive)
        if activeSpatial {
            var unused: TimeInterval?
            let subReach = hitReach(of: sub, animations: subActive, includeStatic: true, mode: .activeOnly, earliestDelay: &unused)
            if Self.mapReachToParent(subReach, from: sub, to: parent, animations: subActive).contains(pInParent) {
                return .active
            }
        }
        var result: HitAnimationWatch = .idle
        let spatialUpcoming = subUpcoming.filter { Self.hasSpatialAnimation([$0.animation]) }
        if activeSpatial || !spatialUpcoming.isEmpty {
            let combined = subActive + subUpcoming.map(\.animation)
            var earliest = subUpcoming.map(\.delay).min()
            let subReach = hitReach(of: sub, animations: combined, includeStatic: true, mode: .activeAndUpcoming, earliestDelay: &earliest)
            if let earliest,
               Self.mapReachToParent(subReach, from: sub, to: parent, animations: combined).contains(pInParent) {
                result.merge(.wake(after: earliest))
            }
        }
        if !activeSpatial {
            let pInSub = SvgScene.convert(pInParent, from: parent, to: sub)
            result.merge(subtreeHitAnimationWatch(sub, at: pInSub, ancestorWatch: ancestorWatch))
        }
        return result
    }

    private static func animationsForMode(_ layer: CALayer, mode: ReachMode, earliestDelay: inout TimeInterval?) -> [CAAnimation] {
        switch mode {
        case .presented:
            return layer.presentedHitAnimations()
        case .activeOnly:
            return layer.activeHitAnimations()
        case .activeAndUpcoming:
            let (active, upcoming) = layer.splitHitAnimations()
            if let d = upcoming.map(\.delay).min() {
                earliestDelay = earliestDelay.map { min($0, d) } ?? d
            }
            return active + upcoming.map(\.animation)
        }
    }

    /// Reachable bounds (in `layer`'s own coordinates) of hit-testable elements inside `layer`
    /// under `mode`, recording the earliest upcoming animation delay when `mode == .activeAndUpcoming`.
    private func hitReach(
        of layer: CALayer,
        animations: [CAAnimation],
        includeStatic: Bool,
        mode: ReachMode,
        earliestDelay: inout TimeInterval?,
        includePasses: Bool = false
    ) -> HitReach {
        let hasAnim = layer.hasHitAnimation
        let shown = hasAnim ? (layer.presentation() ?? layer) : layer
        if layer.isHidden && shown.isHidden && animations.isEmpty { return .none }
        let oid = ObjectIdentifier(layer)
        let mine = node[oid]
        if !includePasses, let mine, passes.contains(mine.uid) { return .none }
        let isGroupBox = mine.map { groupBounds.contains($0.uid) } ?? false
        let childPasses = includePasses || isGroupBox
        let island = mine.flatMap { islands[$0.uid]?.layer }
        let maskAnimated: Bool
        if let mask = layer.mask {
            switch mode {
            case .presented:
                maskAnimated = Self.maskHasPresentedHitAnimation(mask, ignoring: island)
            case .activeOnly:
                maskAnimated = Self.maskHitAnimationWatch(mask, ignoring: island) == .active
            case .activeAndUpcoming:
                let mw = Self.maskHitAnimationWatch(mask, ignoring: island)
                maskAnimated = mw != .idle
                if case .wake(let d) = mw {
                    earliestDelay = earliestDelay.map { min($0, d) } ?? d
                }
            }
        } else {
            maskAnimated = false
        }
        let gather = includeStatic || !animations.isEmpty || maskAnimated || (mode == .presented && hasAnim)
        var reach = HitReach.none
        if let mine, let content = filterShapes[mine.uid] ?? shadows[mine.uid]?.cast {
            let childAnims = Self.animationsForMode(content, mode: mode, earliestDelay: &earliestDelay)
            let child = hitReach(of: content, animations: childAnims, includeStatic: gather, mode: mode, earliestDelay: &earliestDelay, includePasses: childPasses)
            if Self.hasSpatialAnimation(childAnims) {
                reach = Self.mapReachToParent(child, from: content, to: layer, animations: childAnims)
            } else {
                reach = Self.convertReach(child, from: content, to: layer)
            }
        } else {
            if gather, let shape = layer as? CAShapeLayer, let mine, let paint = painted[mine.uid] {
                reach.formUnion(Self.shapeHitReach(shape, paint: paint, animations: animations))
            } else if gather && includePasses, let shape = layer as? CAShapeLayer {
                reach.formUnion(Self.shapeHitReach(shape, paint: .boundingBox, animations: animations))
            }
            if gather, let run = textRuns[oid], (includePasses || !run.passes), !run.cells.isEmpty {
                reach.formUnion(.single(run.cells))
            }
            for sub in layer.sublayers ?? [] where sub !== layer.mask {
                let subAnims = Self.animationsForMode(sub, mode: mode, earliestDelay: &earliestDelay)
                let subReach = hitReach(of: sub, animations: subAnims, includeStatic: gather, mode: mode, earliestDelay: &earliestDelay, includePasses: childPasses)
                reach.formUnion(Self.mapReachToSuperlayer(subReach, from: sub, animations: subAnims))
                if case .unbounded = reach { break }
            }
        }
        if isGroupBox, !reach.isNone {
            if !gather {
                var unused: TimeInterval?
                for sub in layer.sublayers ?? [] where sub !== layer.mask {
                    let subAnims = Self.animationsForMode(sub, mode: mode, earliestDelay: &unused)
                    let subReach = hitReach(of: sub, animations: subAnims, includeStatic: true, mode: mode, earliestDelay: &unused, includePasses: true)
                    reach.formUnion(Self.mapReachToSuperlayer(subReach, from: sub, animations: subAnims))
                    if case .unbounded = reach { break }
                }
            }
            reach = reach.collapsedToUnion()
        }
        if let mask = layer.mask, !maskAnimated,
           let maskBox = Self.staticMaskBounds(mask, in: layer, ignoring: island) {
            reach = reach.clipped(to: maskBox)
        }
        if layer.masksToBounds, shown.masksToBounds, !Self.animatesBounds(animations) {
            let clip = hasAnim ? layer.bounds.union(shown.bounds) : layer.bounds
            reach = reach.clipped(to: clip)
        }
        return reach
    }

    private static func convertReach(_ reach: HitReach, from: CALayer, to: CALayer) -> HitReach {
        switch reach {
        case .none: return .none
        case .unbounded: return .unbounded
        case .bounded(_, let parts):
            var out = HitReach.none
            for part in parts {
                out.formUnion(.single(convertRect(part, from: from, to: to)))
            }
            return out
        }
    }

    /// A finite rect, possibly with no width or height: a horizontal line's
    /// box still sizes a union (`pointer-events: bounding-box`), and `contains`
    /// never matches an empty part on its own.
    private static func validRect(_ r: CGRect) -> Bool {
        !r.isNull && r.minX.isFinite && r.minY.isFinite && r.maxX.isFinite && r.maxY.isFinite
    }

    private static func flattenProperties(_ animations: [CAAnimation], inheritedTiming: CAMediaTimingFunction? = nil) -> [(CAPropertyAnimation, CAMediaTimingFunction?)] {
        var out: [(CAPropertyAnimation, CAMediaTimingFunction?)] = []
        for anim in animations {
            let timing = anim.timingFunction ?? inheritedTiming
            if let prop = anim as? CAPropertyAnimation {
                out.append((prop, timing))
            } else if let group = anim as? CAAnimationGroup, let children = group.animations {
                out.append(contentsOf: flattenProperties(children, inheritedTiming: timing))
            }
        }
        return out
    }

    private static func animatesBounds(_ animations: [CAAnimation]) -> Bool {
        flattenProperties(animations).contains { $0.0.keyPath?.hasPrefix("bounds") == true }
    }

    /// Conservative `[min, max]` progress bounds for `timing` over `[0, 1]` via the cubic Bezier convex hull.
    private static func progressRange(_ timing: CAMediaTimingFunction?) -> (min: CGFloat, max: CGFloat) {
        guard let timing else { return (0, 1) }
        var c1: [Float] = [0, 0], c2: [Float] = [0, 0]
        timing.getControlPoint(at: 1, values: &c1)
        timing.getControlPoint(at: 2, values: &c2)
        let y1 = CGFloat(c1[1]), y2 = CGFloat(c2[1])
        guard y1.isFinite, y2.isFinite else { return (0, 1) }
        return (min(0, y1, y2), max(1, y1, y2))
    }

    /// Conservative `[min, max]` scalar value range for `prop` (nil when unbounded or non-numeric).
    private static func scalarRange(_ prop: CAPropertyAnimation, fallbackTiming: CAMediaTimingFunction?, base: CGFloat) -> (min: CGFloat, max: CGFloat)? {
        guard !prop.isCumulative else { return nil }
        var lo = CGFloat.infinity, hi = -CGFloat.infinity
        func addSegment(_ a: CGFloat, _ b: CGFloat, timing: CAMediaTimingFunction?, discrete: Bool) {
            lo = min(lo, a, b); hi = max(hi, a, b)
            guard !discrete else { return }
            let pr = progressRange(timing)
            if pr.min < 0 || pr.max > 1 {
                let d = b - a
                lo = min(lo, a + pr.min * d, a + pr.max * d)
                hi = max(hi, a + pr.min * d, a + pr.max * d)
            }
        }
        if let kf = prop as? CAKeyframeAnimation {
            guard let vals = kf.values, !vals.isEmpty else { return nil }
            var nums: [CGFloat] = []
            nums.reserveCapacity(vals.count)
            for v in vals {
                guard let n = v as? NSNumber, n.doubleValue.isFinite else { return nil }
                nums.append(CGFloat(n.doubleValue))
            }
            if nums.count == 1 {
                lo = nums[0]; hi = nums[0]
            } else {
                let discrete = kf.calculationMode == .discrete
                let timings = kf.timingFunctions
                for i in 0..<(nums.count - 1) {
                    let tf = (timings != nil && i < timings!.count) ? timings![i] : fallbackTiming
                    addSegment(nums[i], nums[i + 1], timing: tf, discrete: discrete)
                }
            }
        } else if let basic = prop as? CABasicAnimation {
            guard basic.byValue == nil, basic.fromValue != nil || basic.toValue != nil else { return nil }
            let from: CGFloat
            if let fv = basic.fromValue {
                guard let n = fv as? NSNumber, n.doubleValue.isFinite else { return nil }
                from = CGFloat(n.doubleValue)
            } else { from = base }
            let to: CGFloat
            if let tv = basic.toValue {
                guard let n = tv as? NSNumber, n.doubleValue.isFinite else { return nil }
                to = CGFloat(n.doubleValue)
            } else { to = base }
            addSegment(from, to, timing: fallbackTiming, discrete: false)
        } else {
            return nil
        }
        guard lo.isFinite, hi.isFinite else { return nil }
        return prop.isAdditive ? (min(base, base + lo), max(base, base + hi)) : (min(base, lo), max(base, hi))
    }

    private static func pathSegmentUnion(_ a: CGRect, _ b: CGRect, timing: CAMediaTimingFunction?, discrete: Bool) -> CGRect {
        var out = a.union(b)
        guard !discrete, !a.isNull, !b.isNull else { return out }
        let pr = progressRange(timing)
        guard pr.min < 0 || pr.max > 1 else { return out }
        func mix(_ loA: CGFloat, _ hiA: CGFloat, _ loB: CGFloat, _ hiB: CGFloat, _ u: CGFloat) -> (CGFloat, CGFloat) {
            let w = 1 - u
            let c1 = w * loA + u * loB, c2 = w * loA + u * hiB, c3 = w * hiA + u * loB, c4 = w * hiA + u * hiB
            return (min(c1, c2, c3, c4), max(c1, c2, c3, c4))
        }
        for u in [pr.min, pr.max] {
            let xr = mix(a.minX, a.maxX, b.minX, b.maxX, u)
            let yr = mix(a.minY, a.maxY, b.minY, b.maxY, u)
            out = out.union(CGRect(x: xr.0, y: yr.0, width: xr.1 - xr.0, height: yr.1 - yr.0))
        }
        return out
    }

    /// Conservative hit-testable extent in `shape`'s own coordinates across `path`/`r`/`lineWidth` animations.
    private static func shapeHitReach(_ shape: CAShapeLayer, paint: HitPaint, animations: [CAAnimation]) -> HitReach {
        switch paint {
        case .emptyBoundingBox, .paints(fill: false, stroke: false):
            return .none
        default: break
        }
        let hasAnim = shape.hasHitAnimation
        var maxWidth = shape.lineWidth
        if hasAnim, let shown = shape.presentation() { maxWidth = max(maxWidth, shown.lineWidth) }
        var box = CGRect.null
        func pathBox(_ any: Any?) -> CGRect? {
            guard let any else { return nil }
            let cf = any as AnyObject
            guard CFGetTypeID(cf) == CGPath.typeID else { return nil }
            let path = cf as! CGPath
            return path.isEmpty ? .null : path.boundingBoxOfPath
        }
        if let path = shape.path, !path.isEmpty { box = box.union(path.boundingBoxOfPath) }
        if hasAnim, let shown = shape.presentation()?.path, !shown.isEmpty { box = box.union(shown.boundingBoxOfPath) }
        if case .localBoundingBox(let local, let inv) = paint, !local.isNull, inv.a * inv.d - inv.b * inv.c != 0 {
            box = box.union(local.applying(inv.inverted()))
        }
        for (prop, timing) in flattenProperties(animations) {
            guard let key = prop.keyPath else { return .unbounded }
            if key == "path" || key == "r" {
                if let kf = prop as? CAKeyframeAnimation, let vals = kf.values, !vals.isEmpty {
                    var boxes: [CGRect] = []
                    boxes.reserveCapacity(vals.count)
                    for v in vals {
                        guard let b = pathBox(v) else { return .unbounded }
                        boxes.append(b)
                    }
                    let discrete = kf.calculationMode == .discrete
                    let timings = kf.timingFunctions
                    if boxes.count == 1 {
                        if !boxes[0].isNull { box = box.union(boxes[0]) }
                    } else {
                        for i in 0..<(boxes.count - 1) {
                            let tf = (timings != nil && i < timings!.count) ? timings![i] : timing
                            box = box.union(pathSegmentUnion(boxes[i], boxes[i + 1], timing: tf, discrete: discrete))
                        }
                    }
                } else if let basic = prop as? CABasicAnimation, basic.byValue == nil,
                          basic.fromValue != nil || basic.toValue != nil {
                    let bFrom = basic.fromValue != nil ? pathBox(basic.fromValue) : (shape.path.map { $0.isEmpty ? .null : $0.boundingBoxOfPath } ?? .null)
                    let bTo = basic.toValue != nil ? pathBox(basic.toValue) : (shape.path.map { $0.isEmpty ? .null : $0.boundingBoxOfPath } ?? .null)
                    guard let bFrom, let bTo else { return .unbounded }
                    box = box.union(pathSegmentUnion(bFrom, bTo, timing: timing, discrete: false))
                } else {
                    return .unbounded
                }
            } else if key == "lineWidth" {
                guard let r = scalarRange(prop, fallbackTiming: timing, base: shape.lineWidth) else { return .unbounded }
                maxWidth = max(maxWidth, r.max)
            }
        }
        if case .paints(_, true) = paint, !box.isNull {
            let reach = strokeReach(shape, lineWidth: maxWidth) + 0.5
            box = box.insetBy(dx: -reach, dy: -reach)
        } else if !box.isNull {
            box = box.insetBy(dx: -0.5, dy: -0.5)
        }
        return .single(box)
    }

    private static func decomposeAffine(_ m: CGAffineTransform) -> (sx: CGFloat, sy: CGFloat, rz: CGFloat, tx: CGFloat, ty: CGFloat)? {
        let sxMag = hypot(m.a, m.b), syMag = hypot(m.c, m.d)
        let det = m.a * m.d - m.b * m.c
        let candidates: [(CGFloat, CGFloat, CGFloat)]
        if sxMag == 0 && syMag == 0 {
            candidates = [(0, 0, 0)]
        } else if sxMag == 0 {
            candidates = [(0, syMag, atan2(-m.c, m.d)), (0, -syMag, atan2(m.c, -m.d))]
        } else if syMag == 0 {
            candidates = [(sxMag, 0, atan2(m.b, m.a)), (-sxMag, 0, atan2(-m.b, -m.a))]
        } else if det >= 0 {
            candidates = [(sxMag, syMag, atan2(m.b, m.a)), (-sxMag, -syMag, atan2(-m.b, -m.a))]
        } else {
            candidates = [(sxMag, -syMag, atan2(m.b, m.a)), (-sxMag, syMag, atan2(-m.b, -m.a))]
        }
        for (sx, sy, rz) in candidates {
            let c = cos(rz), s = sin(rz)
            if abs(sx * c - m.a) <= 1e-3 && abs(sx * s - m.b) <= 1e-3
                && abs(-sy * s - m.c) <= 1e-3 && abs(sy * c - m.d) <= 1e-3 {
                return (sx, sy, rz, m.tx, m.ty)
            }
        }
        return nil
    }

    private static func rotatedBounds(_ rect: CGRect, angles: (min: CGFloat, max: CGFloat)) -> CGRect {
        let corners = [
            CGPoint(x: rect.minX, y: rect.minY), CGPoint(x: rect.maxX, y: rect.minY),
            CGPoint(x: rect.minX, y: rect.maxY), CGPoint(x: rect.maxX, y: rect.maxY),
        ]
        if angles.max - angles.min >= 2 * .pi {
            let r = corners.reduce(CGFloat(0)) { max($0, hypot($1.x, $1.y)) }
            return CGRect(x: -r, y: -r, width: 2 * r, height: 2 * r)
        }
        var minX = CGFloat.infinity, maxX = -CGFloat.infinity, minY = CGFloat.infinity, maxY = -CGFloat.infinity
        func add(_ pt: CGPoint, at angle: CGFloat) {
            let c = cos(angle), s = sin(angle)
            let x = pt.x * c - pt.y * s, y = pt.x * s + pt.y * c
            minX = min(minX, x); maxX = max(maxX, x); minY = min(minY, y); maxY = max(maxY, y)
        }
        let twoPi = 2 * CGFloat.pi
        for pt in corners {
            add(pt, at: angles.min)
            if angles.max != angles.min {
                add(pt, at: angles.max)
                let base = atan2(-pt.y, pt.x)
                for k in 0..<4 {
                    let target = base + CGFloat(k) * (.pi / 2)
                    let theta = target + ceil((angles.min - target) / twoPi) * twoPi
                    if theta >= angles.min && theta <= angles.max { add(pt, at: theta) }
                }
            }
        }
        return CGRect(x: minX, y: minY, width: maxX - minX, height: maxY - minY)
    }

    private static func applyParentSublayerTransform(_ rect: CGRect, parent: CALayer) -> CGRect? {
        func mapOne(_ r: CGRect, transform t3d: CATransform3D, bounds: CGRect, anchor: CGPoint) -> CGRect? {
            if CATransform3DIsIdentity(t3d) { return r }
            guard CATransform3DIsAffine(t3d) else { return nil }
            let st = CATransform3DGetAffineTransform(t3d)
            let pa = CGPoint(x: bounds.minX + anchor.x * bounds.width, y: bounds.minY + anchor.y * bounds.height)
            return r.offsetBy(dx: -pa.x, dy: -pa.y).applying(st).offsetBy(dx: pa.x, dy: pa.y)
        }
        guard var out = mapOne(rect, transform: parent.sublayerTransform, bounds: parent.bounds, anchor: parent.anchorPoint) else { return nil }
        if parent.hasHitAnimation, let ps = parent.presentation() {
            guard let shown = mapOne(rect, transform: ps.sublayerTransform, bounds: ps.bounds, anchor: ps.anchorPoint) else { return nil }
            out = out.union(shown)
        }
        return out
    }

    /// Map `reach` from `layer`'s local space into `layer.superlayer`'s coordinates, accounting for
    /// any active `transform.*` or `position.*` Core Animations and forwards-filled/paused transforms.
    private static func mapReachToSuperlayer(_ reach: HitReach, from layer: CALayer, animations: [CAAnimation]) -> HitReach {
        guard case .bounded(_, let parts) = reach else { return reach }
        guard let parent = layer.superlayer else { return reach }
        let props = flattenProperties(animations)
        let spatial = props.filter { p in
            guard let k = p.0.keyPath else { return true }
            return k.hasPrefix("transform") || k.hasPrefix("position") || k.hasPrefix("bounds")
        }
        if spatial.isEmpty {
            return convertReach(reach, from: layer, to: parent)
        }
        let hasAnim = layer.hasHitAnimation
        let shown = hasAnim ? (layer.presentation() ?? layer) : layer
        guard CATransform3DIsAffine(layer.transform), CATransform3DIsAffine(shown.transform) else { return .unbounded }
        let m = layer.affineTransform(), sm = shown.affineTransform()
        let includeShown = hasAnim && sm != m
        let anchor = CGPoint(
            x: layer.bounds.minX + layer.anchorPoint.x * layer.bounds.width,
            y: layer.bounds.minY + layer.anchorPoint.y * layer.bounds.height
        )
        var needsDecompose = false
        for (prop, _) in spatial {
            guard let key = prop.keyPath else { return .unbounded }
            switch key {
            case "transform.translation.x", "transform.translation.y", "position.x", "position.y": break
            case "transform.scale.x", "transform.scale.y", "transform.scale", "transform.rotation.z": needsDecompose = true
            default: return .unbounded
            }
        }
        func sweepDecomposed(_ r0: CGRect, base: (sx: CGFloat, sy: CGFloat, rz: CGFloat, tx: CGFloat, ty: CGFloat), posBase: CGPoint) -> CGRect? {
            var posX = (min(posBase.x, shown.position.x), max(posBase.x, shown.position.x))
            var posY = (min(posBase.y, shown.position.y), max(posBase.y, shown.position.y))
            var tx = (min(base.tx, sm.tx), max(base.tx, sm.tx))
            var ty = (min(base.ty, sm.ty), max(base.ty, sm.ty))
            var sx = (base.sx, base.sx), sy = (base.sy, base.sy), rz = (base.rz, base.rz)
            for (prop, timing) in spatial {
                guard let key = prop.keyPath else { return nil }
                switch key {
                case "transform.translation.x":
                    guard let r = scalarRange(prop, fallbackTiming: timing, base: base.tx) else { return nil }
                    tx = (min(tx.0, r.min), max(tx.1, r.max))
                case "transform.translation.y":
                    guard let r = scalarRange(prop, fallbackTiming: timing, base: base.ty) else { return nil }
                    ty = (min(ty.0, r.min), max(ty.1, r.max))
                case "position.x":
                    guard let r = scalarRange(prop, fallbackTiming: timing, base: posBase.x) else { return nil }
                    posX = (min(posX.0, r.min), max(posX.1, r.max))
                case "position.y":
                    guard let r = scalarRange(prop, fallbackTiming: timing, base: posBase.y) else { return nil }
                    posY = (min(posY.0, r.min), max(posY.1, r.max))
                case "transform.scale.x":
                    guard let r = scalarRange(prop, fallbackTiming: timing, base: base.sx) else { return nil }
                    sx = (min(sx.0, r.min), max(sx.1, r.max))
                case "transform.scale.y":
                    guard let r = scalarRange(prop, fallbackTiming: timing, base: base.sy) else { return nil }
                    sy = (min(sy.0, r.min), max(sy.1, r.max))
                case "transform.scale":
                    guard let rx = scalarRange(prop, fallbackTiming: timing, base: base.sx),
                          let ry = scalarRange(prop, fallbackTiming: timing, base: base.sy) else { return nil }
                    sx = (min(sx.0, rx.min), max(sx.1, rx.max))
                    sy = (min(sy.0, ry.min), max(sy.1, ry.max))
                case "transform.rotation.z":
                    guard let r = scalarRange(prop, fallbackTiming: timing, base: base.rz) else { return nil }
                    rz = (min(rz.0, r.min), max(rz.1, r.max))
                default: return nil
                }
            }
            let xs = [r0.minX * sx.0, r0.minX * sx.1, r0.maxX * sx.0, r0.maxX * sx.1]
            let ys = [r0.minY * sy.0, r0.minY * sy.1, r0.maxY * sy.0, r0.maxY * sy.1]
            let scaled = CGRect(x: xs.min()!, y: ys.min()!, width: xs.max()! - xs.min()!, height: ys.max()! - ys.min()!)
            let rotated = rotatedBounds(scaled, angles: rz)
            return CGRect(
                x: rotated.minX + tx.0 + posX.0,
                y: rotated.minY + ty.0 + posY.0,
                width: rotated.width + (tx.1 - tx.0) + (posX.1 - posX.0),
                height: rotated.height + (ty.1 - ty.0) + (posY.1 - posY.0)
            )
        }
        let baseM: (sx: CGFloat, sy: CGFloat, rz: CGFloat, tx: CGFloat, ty: CGFloat)?
        let baseSM: (sx: CGFloat, sy: CGFloat, rz: CGFloat, tx: CGFloat, ty: CGFloat)?
        if needsDecompose {
            guard let dm = decomposeAffine(m) else { return .unbounded }
            baseM = dm
            if includeShown {
                guard let dsm = decomposeAffine(sm) else { return .unbounded }
                baseSM = dsm
            } else {
                baseSM = nil
            }
        } else {
            baseM = nil; baseSM = nil
        }
        var out = HitReach.none
        for rect in parts where validRect(rect) {
            let r0 = rect.offsetBy(dx: -anchor.x, dy: -anchor.y)
            var subRect: CGRect
            if !needsDecompose {
                var posX = (min(layer.position.x, shown.position.x), max(layer.position.x, shown.position.x))
                var posY = (min(layer.position.y, shown.position.y), max(layer.position.y, shown.position.y))
                var tx = (min(m.tx, sm.tx), max(m.tx, sm.tx))
                var ty = (min(m.ty, sm.ty), max(m.ty, sm.ty))
                for (prop, timing) in spatial {
                    guard let key = prop.keyPath else { return .unbounded }
                    switch key {
                    case "transform.translation.x":
                        guard let r = scalarRange(prop, fallbackTiming: timing, base: m.tx) else { return .unbounded }
                        tx = (min(tx.0, r.min), max(tx.1, r.max))
                        if includeShown, let rs = scalarRange(prop, fallbackTiming: timing, base: sm.tx) {
                            tx = (min(tx.0, rs.min), max(tx.1, rs.max))
                        }
                    case "transform.translation.y":
                        guard let r = scalarRange(prop, fallbackTiming: timing, base: m.ty) else { return .unbounded }
                        ty = (min(ty.0, r.min), max(ty.1, r.max))
                        if includeShown, let rs = scalarRange(prop, fallbackTiming: timing, base: sm.ty) {
                            ty = (min(ty.0, rs.min), max(ty.1, rs.max))
                        }
                    case "position.x":
                        guard let r = scalarRange(prop, fallbackTiming: timing, base: layer.position.x) else { return .unbounded }
                        posX = (min(posX.0, r.min), max(posX.1, r.max))
                        if includeShown, let rs = scalarRange(prop, fallbackTiming: timing, base: shown.position.x) {
                            posX = (min(posX.0, rs.min), max(posX.1, rs.max))
                        }
                    case "position.y":
                        guard let r = scalarRange(prop, fallbackTiming: timing, base: layer.position.y) else { return .unbounded }
                        posY = (min(posY.0, r.min), max(posY.1, r.max))
                        if includeShown, let rs = scalarRange(prop, fallbackTiming: timing, base: shown.position.y) {
                            posY = (min(posY.0, rs.min), max(posY.1, rs.max))
                        }
                    default: return .unbounded
                    }
                }
                var lin = r0.applying(CGAffineTransform(a: m.a, b: m.b, c: m.c, d: m.d, tx: 0, ty: 0))
                if includeShown {
                    lin = lin.union(r0.applying(CGAffineTransform(a: sm.a, b: sm.b, c: sm.c, d: sm.d, tx: 0, ty: 0)))
                }
                subRect = CGRect(
                    x: lin.minX + tx.0 + posX.0,
                    y: lin.minY + ty.0 + posY.0,
                    width: lin.width + (tx.1 - tx.0) + (posX.1 - posX.0),
                    height: lin.height + (ty.1 - ty.0) + (posY.1 - posY.0)
                )
            } else {
                guard let dm = baseM, var swept = sweepDecomposed(r0, base: dm, posBase: layer.position) else { return .unbounded }
                if let dsm = baseSM {
                    guard let shownSwept = sweepDecomposed(r0, base: dsm, posBase: shown.position) else { return .unbounded }
                    swept = swept.union(shownSwept)
                }
                subRect = swept
            }
            // Always cover the live presented frame too so settling never misses an in-flight position.
            let shownSub = r0.applying(sm).offsetBy(dx: shown.position.x, dy: shown.position.y)
            if validRect(shownSub) { subRect = subRect.union(shownSub) }
            guard let mapped = applyParentSublayerTransform(subRect, parent: parent) else { return .unbounded }
            out.formUnion(.single(mapped.insetBy(dx: -0.5, dy: -0.5)))
        }
        return out
    }
}
