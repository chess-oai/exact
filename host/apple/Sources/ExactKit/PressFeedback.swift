// Press feedback (LLP 1061 D2): while a finger (a mouse button on macOS)
// holds a pressable node down inside its box, the node shows its
// `-exact-press-scale`, eased in and eased back on release or cancel, each
// edge on its timing (D7 "Timing", PressTiming.swift): 120 ms unless a
// written `transition` says otherwise.
// The host owns it end to end — touch-down to the first scaled frame never
// waits for the runner — and it composes with the motion engine by folding
// into the one transform every writer goes through (`applyTransform`): an
// engine write mid-press keeps the press, a press mid-transition keeps the
// engine's value. Reduced motion keeps this feedback. The tap is unchanged:
// `pressed` and the scroll view's cancel decide it, as before. Every
// transform turns about the node's `transform-origin` (LLP 1061 D6).
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// One node's press factor, eased from `from` to `to` since `start`.
package struct PressFeedback {
    var from: CGFloat = 1, to: CGFloat = 1, start: CFTimeInterval = 0
    /// An authored timing's curve (PressTiming.swift); nil for the
    /// platform's, `duration` on `timing`.
    var curve: PressCurve?
    /// A release that came before the press was ever on screen, held one
    /// frame with the press landed at its pressed value (D7 "Timing" item
    /// 3): UIKit's delayed touches hand a quick tap in a scroll view its down
    /// and its up in one turn.
    var releaseHeld = false
    #if os(iOS) || os(tvOS)
    /// The origin's offset from the centre the render server's ease was
    /// built about; nil while none runs.
    var easedAbout: CGPoint?
    /// When the platform's dim (LLP 1115, `dimPress`) went down; nil while
    /// none is held.
    var dimmedAt: CFTimeInterval?
    /// True once a `pressDim` Core Animation has been added to the layer, so
    /// unpressed recycled views skip `layer.animationKeys()` inspection.
    var hasDim = false
    /// The dim opacity depth the current `"pressDim"` edge was built for.
    var dimDepth: Float = 0
    #endif
    /// In and back alike: a fast settle that reads as a physical give.
    package static let duration: CFTimeInterval = 0.12
    /// `ease` as Core Animation's curve, for the render server's ease.
    package static let timing = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
    /// Shorter than one 60 Hz frame: a press this young was never presented.
    static let unseen: CFTimeInterval = 1.0 / 60

    var idle: Bool { from == 1 && to == 1 && curve?.moves != true }
    /// As a node that was never pressed holds it.
    var atRest: Bool { rests(at: 1) }
    /// Held at `value` since time 0, with nothing pending.
    func rests(at value: CGFloat) -> Bool {
        #if os(iOS) || os(tvOS)
        if easedAbout != nil || dimmedAt != nil { return false }
        #endif
        return from == value && to == value && start == 0 && !releaseHeld
    }
    func factor(at t: CFTimeInterval) -> CGFloat {
        guard let curve else { return from + (to - from) * CGFloat(Self.ease(min(1, max(0, (t - start) / Self.duration)))) }
        return curve.moves && t - start < curve.end ? curve.value(curve.progress(t - start)) : to
    }
    /// Whether it has ended by `t`; a press that landed has, whenever asked.
    func settled(at t: CFTimeInterval) -> Bool { curve?.moves == false || t >= settles }
    /// Re-aim from wherever the factor is now, on the platform's ease: a
    /// release mid-ease never jumps.
    mutating func aim(_ target: CGFloat, at t: CFTimeInterval) {
        guard target != to else { return }
        from = factor(at: t); to = target; start = t; curve = nil
    }
    /// CSS `cubic-bezier(x1, y1, x2, y2)` at `x`, the platform's by default:
    /// Newton's method on the curve's x, bisection when the slope is too flat
    /// to trust.
    static func ease(_ x: Double, _ x1: Double = 0.16, _ y1: Double = 1, _ x2: Double = 0.3, _ y2: Double = 1) -> Double {
        if x <= 0 { return 0 }
        if x >= 1 { return 1 }
        let cx = 3 * x1, bx = 3 * (x2 - x1) - cx, ax = 1 - cx - bx
        let cy = 3 * y1, by = 3 * (y2 - y1) - cy, ay = 1 - cy - by
        func curveX(_ t: Double) -> Double { ((ax * t + bx) * t + cx) * t }
        func curveY(_ t: Double) -> Double { ((ay * t + by) * t + cy) * t }
        var t = x
        for _ in 0..<8 {
            let error = curveX(t) - x
            if abs(error) < 1e-7 { return curveY(t) }
            let slope = (3 * ax * t + 2 * bx) * t + cx
            if abs(slope) < 1e-6 { break }
            t -= error / slope
        }
        var (lo, hi) = (0.0, 1.0)
        t = x
        while hi - lo > 1e-7 {
            if curveX(t) < x { lo = t } else { hi = t }
            t = (lo + hi) / 2
        }
        return curveY(t)
    }
}

extension NodeView {
    /// The factor on screen now; 1 outside a press.
    var pressFactor: CGFloat { press.idle ? 1 : press.factor(at: CACurrentMediaTime()) }
    /// The factor `applyTransform` folds into the scale: on iOS the press's
    /// target, which Core Animation eases toward (`easePress`); on macOS
    /// the factor now, a frame at a time (`PressClock`). LLP 1061 D2.
    var pressModelFactor: CGFloat {
        #if os(iOS) || os(tvOS)
        press.idle ? 1 : press.to
        #else
        pressFactor
        #endif
    }

    /// `pressed` changed: ease toward the pressed scale and paint (LLP 1061
    /// D7, PressPaint.swift), or back; a node that declares neither shows
    /// the platform's press instead: iOS's dim (LLP 1115, `dimPress`), the
    /// Mac's pressed effect (LLP 1115.000 D6, `tintPress`,
    /// Mac/PressLookMac.swift).
    func pressChanged() {
        if !pressed { pressPaint.outside = false }
        // A press held (HeldState.swift) shows as long as it is held: a real
        // press down on the node as it was held is taken over, and its
        // release shows nothing (the click is still its own).
        if holds("active") { return }
        if pressed { pressHaptic() }
        showPress(pressed)
    }
    /// The press shown (`down`), or taken off, at `now` on the host's
    /// clock: the scale and the paint, or the platform's own. A held press
    /// (HeldState.swift) shows it as a real press does, with no haptic.
    func showPress(_ down: Bool, at now: CFTimeInterval = CACurrentMediaTime()) {
        #if os(iOS)
        if presenter?.groupedLists?.press(self, down: down) == true {
            paintPress(false, instantly: true, at: now); aimPress(false, release: true, at: now); dimPress(false, instantly: true)
            return
        }
        #endif
        if isNativeButton { heldHighlight(); return }
        // What a press shows goes at its release whatever the style says now:
        // an authored look the style dropped while held included.
        if !down || !authorsPress { paintPress(false, instantly: down, at: now); aimPress(false, release: true, at: now) }
        #if os(iOS)
        // A list's row is its cell: the cell's ground, not the dim (LLP 1115.000 D16).
        if presenter?.rowCells.press(self, down) == true { return }
        if platformPressDims { dimPress(down); return }
        dimPress(false, instantly: down)
        #elseif os(macOS)
        if platformPressTints { tintPress(down); return }
        tintPress(false)
        #endif
        guard down else { return }
        paintPress(true, at: now)
        aimPress(true, at: now)
    }
    /// The pointer moved while pressed: the feedback follows whether it is
    /// still inside, as the tap's own acceptance does on release (a press
    /// held stays as it is).
    func pressFollows(inside: Bool) {
        guard pressed else { return }
        pressPaint.outside = !inside
        if holds("active") { return }
        if !inside { paintPress(false); aimPress(false) }
        #if os(iOS)
        if presenter?.groupedLists?.press(self, down: inside) == true { return }
        if presenter?.rowCells.press(self, inside) == true { return }
        if platformPressDims { dimPress(inside); return }
        #elseif os(macOS)
        if platformPressTints { tintPress(inside); return }
        #endif
        guard inside else { return }
        paintPress(true)
        aimPress(true)
    }

    private func aimPress(_ down: Bool, release: Bool = false, at now: CFTimeInterval = CACurrentMediaTime()) {
        let target = down ? number("press_scale", 1) : 1
        guard target > 0 else { return }
        // Under the agent's clock (LLP 1012) nothing moves between two
        // operations: the press lands, as UIKit's animations are skipped.
        if ExactEnv.agentFreezes {
            if target != press.to { press = target == 1 ? PressFeedback() : PressFeedback(from: target, to: target, start: now, curve: .still); applyTransform() }
            return
        }
        if down { press.releaseHeld = false }
        if release, press.to != 1, now - press.start < PressFeedback.unseen {
            // Released before the press was presented (D7 "Timing" item 3):
            // it lands pressed at once and is let go a frame later.
            (press.from, press.start, press.curve, press.releaseHeld) = (press.to, now, .still, true)
            showScale()
            releaseWhenSeen()
            return
        }
        guard target != press.to else { return }
        aimScale(down, at: now)
        showScale()
    }

    /// A held release goes a frame after the press landed.
    private func releaseWhenSeen() {
        let start = press.start
        DispatchQueue.main.asyncAfter(deadline: .now() + PressFeedback.unseen) { [weak self] in
            guard let self, press.releaseHeld, press.start == start else { return }
            press.releaseHeld = false
            aimScale(false, at: max(CACurrentMediaTime(), start + PressFeedback.unseen))
            showScale()
        }
    }

    /// The scale as aimed, on screen: Core Animation's on iOS, `PressClock`'s
    /// frames on macOS.
    private func showScale() {
        #if os(iOS) || os(tvOS)
        easePress()
        #else
        applyTransform()
        PressClock.shared.run(self)
        #endif
    }

    /// The scale toward the press (`down`) or back, on that edge's timing (D7
    /// "Timing"): an edge the scale is already on keeps its timing.
    private func aimScale(_ down: Bool, at now: CFTimeInterval) {
        let pressed = number("press_scale", 1)
        press.aim(down ? pressed : 1, at: now, timing: PressEdgeTiming.of(style, .scale, down: down), property: .scale,
                  rest: 1, pressed: pressed, distance: Double(abs(pressed - 1)))
    }

    /// The used `translate`: its lengths, and its percentages of the reference
    /// box resolved against the box as it stands now, as CSS resolves them,
    /// so a box that changes size stays where `-50% -50%` puts it.
    package var translate: CGPoint {
        let box = transformReferenceBox
        return CGPoint(x: translatePx.x + translatePercent.x / 100 * box.width, y: translatePx.y + translatePercent.y / 100 * box.height)
    }

    #if os(iOS) || os(tvOS)
    /// The press reaches the screen as Core Animation's, with no frame of
    /// it on the main thread: the model takes the target at once
    /// (`applyTransform`), and an additive animation eases the difference
    /// from what shows to nothing on the render server. An engine write
    /// mid-ease changes the model under it, so neither overwrites the
    /// other; a re-aim replaces it from what shows.
    private func easePress() {
        applyTransform()
        guard press.to > 0, press.moves else { stopPressEase(); return }
        addPressEase()
        idleWhenSettled()
    }
    /// The ease from the factor at the aim to the target, about the origin
    /// as it stands now, begun when the aim was: rebuilt part way through it
    /// keeps its progress.
    private func addPressEase() {
        // A flying view shows the flight's geometry alone.
        guard flightLook == nil else { return }
        // Composed before the model, the scale about the origin is inside a
        // box's rotation too, out of the screen's plane or not: it commutes
        // with the model's own scale there.
        let o = transformOriginPoint, to = press.to
        let ease = press.animation("transform", on: layer) { CATransform3DMakeAffineTransform(self.pressScale($0 / to)) }
        ease.isAdditive = true
        // Through a delay, where it starts.
        ease.fillMode = .backwards
        layer.add(ease, forKey: "press")
        press.easedAbout = CGPoint(x: o.x - bounds.midX, y: o.y - bounds.midY)
        // A one-axis clip above fits the ease's extent, not the model's.
        overflowClipGeometryChanged()
    }
    /// No ease of the press on the render server: a view taken for another
    /// node, or one a flight carries, shows its own transform alone.
    package func stopPressEase() {
        #if os(iOS)
        dimPress(false, instantly: true)
        #endif
        guard press.easedAbout != nil || layer.animation(forKey: "press") != nil else { return }
        layer.removeAnimation(forKey: "press")
        press.easedAbout = nil
    }
    /// The model's origin moved under a running ease (the box resized):
    /// the ease again, about the new one.
    private func followPressEase(about d: CGPoint) {
        guard let about = press.easedAbout, about != d else { return }
        if press.settled(at: CACurrentMediaTime()) { press.easedAbout = nil; return }
        addPressEase()
    }
    /// A scale by `k` about `transform-origin`, in the layer's own space:
    /// before the model's translate and rotate, as the press's own factor.
    private func pressScale(_ k: CGFloat) -> CGAffineTransform {
        let o = transformOriginPoint, d = CGPoint(x: o.x - bounds.midX, y: o.y - bounds.midY)
        return Self.pressScale(k, about: d, through: transformMatrix)
    }
    /// A settled release is idle again, its transform exactly the engine's.
    private func idleWhenSettled() {
        let start = press.start
        DispatchQueue.main.asyncAfter(deadline: .now() + max(0, press.settles - CACurrentMediaTime())) { [weak self] in
            guard let self, press.start == start, press.to == 1, !press.releaseHeld else { return }
            press = PressFeedback()
        }
    }
    #endif

    /// Whether `transform-origin` and a percentage `translate` resolve
    /// against the content box (`transform-box: content-box` or `fill-box`,
    /// CSS Transforms 1 §5). Only a box with a `transform` list reads
    /// `transform-box` here; any other resolves them against its border box,
    /// where `frame()` and the web take the content box (`QUEUE.md`).
    var usesContentTransformBox: Bool {
        guard style["transform"] != nil else { return false }
        let box = style["transform_box"]?.string
        return box == "content-box" || box == "fill-box"
    }

    /// The reference box `transform-origin` and percentage `translate` resolve
    /// against: the kernel's resolved content box for `content-box`/`fill-box`
    /// (including native fields, whose `contentBox()` reads numeric padding
    /// rows), else the laid-out border box (`laidOutBox`).
    var transformReferenceBox: CGRect {
        guard usesContentTransformBox else { return laidOutBox }
        let layout = layoutBounds
        var box = kernelContentBox.map { $0.offsetBy(dx: layout.minX, dy: layout.minY) } ?? contentBox()
        #if os(macOS)
        // A legacy scrollbar's gutter lies between the border and the padding
        // (CSS Overflow 3 §3.2); layout took the one this scroller reported.
        if let gutter = scroll?.reported, gutter != (0, 0) {
            if userInterfaceLayoutDirection == .rightToLeft { box.origin.x += gutter.right }
            box.size = CGSize(width: max(0, box.width - gutter.right), height: max(0, box.height - gutter.bottom))
        }
        #endif
        return box
    }

    /// `transform-origin` in the box's own coordinates (LLP 1061 D6): each
    /// axis points or `{"pct": n}` of the reference box; its centre when unset.
    var transformOriginPoint: CGPoint {
        Self.resolveTransformOrigin(style, in: transformReferenceBox)
    }

    package static func resolveTransformOrigin(_ style: NodeStyle, in bounds: CGRect) -> CGPoint {
        let axes = style["transform_origin"]?.array ?? []
        func axis(_ i: Int, _ size: CGFloat) -> CGFloat {
            guard axes.count == 2 else { return size / 2 }
            if let points = axes[i].number { return points }
            if case .object(let o) = axes[i], let pct = o["pct"]?.number { return size * pct / 100 }
            return size / 2
        }
        return CGPoint(x: bounds.minX + axis(0, bounds.width), y: bounds.minY + axis(1, bounds.height))
    }

    /// The box's `transform` list as one matrix (LLP 1055.000 D5), nil
    /// without one. A singular list arrives as the zero matrix: the box
    /// draws nothing and takes no press (CSS Transforms 1 §6).
    var listMatrix: CGAffineTransform? {
        guard let m = style["transform"]?.numbers, m.count == 6 else { return nil }
        return CGAffineTransform(a: m[0], b: m[1], c: m[2], d: m[3], tx: m[4], ty: m[5])
    }

    /// Whether this box's own transform collapses it to zero area (CSS Transforms 1 §6).
    var hasSingularTransform: Bool {
        if scale.x == 0 || scale.y == 0 { return true }
        guard let m = listMatrix else { return false }
        let det = m.a * m.d - m.b * m.c
        return det == 0 || !det.isFinite
    }

    /// What of the list the layer composes after `scale`, about
    /// `transform-origin`: all of it, identity without one.
    var transformMatrix: CGAffineTransform {
        guard let m = listMatrix else { return .identity }
        #if os(macOS)
        // An iframe's web view and a grouped glass are placed by view
        // geometry, which cannot shear (the `hosts` entry in `schema.json`):
        // when geometry carries the upright list the layer leaves it out;
        // otherwise the layer takes the upright list without shear.
        if glassGeometry != nil || frameGeometryTransform != nil { return .identity }
        if web != nil { return Self.upright(m) }
        if materialView != nil, #available(macOS 26.0, *), materialView is NSGlassEffectView,
           glassIsolation == nil, nearestGlassGroup() != nil {
            return Self.upright(m)
        }
        #endif
        return m
    }

    /// `m` without its shear: its translation, rotation and axis scales.
    /// A pure x- or y-shear (`b == 0` or `c == 0`) keeps its axis scales
    /// without introducing a rotation; a general matrix decomposes as
    /// `translate · rotate · skewX · scale`.
    static func upright(_ m: CGAffineTransform) -> CGAffineTransform {
        let det = m.a * m.d - m.b * m.c
        guard det != 0, det.isFinite else {
            return CGAffineTransform(a: 0, b: 0, c: 0, d: 0, tx: 0, ty: 0)
        }
        if m.b == 0 || m.c == 0 {
            return CGAffineTransform(a: m.a, b: 0, c: 0, d: m.d, tx: m.tx, ty: m.ty)
        }
        let sx = hypot(m.a, m.b)
        let sy = det / sx
        return CGAffineTransform(a: m.a, b: m.b, c: -m.b * sy / sx, d: m.a * sy / sx, tx: m.tx, ty: m.ty)
    }

    /// A scale by `k` about `o`, as a press folds into `scale`: before the
    /// list's matrix `m`, so taken through it (`m⁻¹ · S(k) · m` about `o`).
    static func pressScale(_ k: CGFloat, about o: CGPoint, through m: CGAffineTransform) -> CGAffineTransform {
        guard !m.isIdentity, m.a * m.d - m.b * m.c != 0 else {
            return CGAffineTransform(translationX: o.x, y: o.y).scaledBy(x: k, y: k).translatedBy(x: -o.x, y: -o.y)
        }
        return CGAffineTransform(translationX: -o.x, y: -o.y).concatenating(m)
            .concatenating(CGAffineTransform(scaleX: k, y: k)).concatenating(m.inverted())
            .concatenating(CGAffineTransform(translationX: o.x, y: o.y))
    }

    #if os(iOS) || os(tvOS)
    package func applyTransform() {
        if flightLook == nil, translatePx == .zero, translatePercent == .zero, rotate == 0,
           scale == CGPoint(x: 1, y: 1), pressModelFactor == 1, press.easedAbout == nil,
           layoutOffset == .zero, stickyOffset == .zero, keyboardLift == 0, controlBarPull == 0,
           contextTransform.isIdentity, zoomFactor == 1, zoomShift == .zero, style["transform"] == nil,
           !standsInSpace, !isNativeButton, pressPaint.shift.from == 0, pressPaint.shift.to == 0, !pressPaint.shift.moves,
           presenter?.boxAnimations.tracks(id) != true,
           presenter?.oneAxisClips.isEmpty != false,
           CATransform3DIsIdentity(layer.transform) {
            return
        }
        let before = layer.transform
        defer { refreshPressTranslation() }
        defer { overflowClipGeometryChanged() }
        defer {
            if !CATransform3DEqualToTransform(before, layer.transform) {
                ImageLink.pixelated?.refresh(under: self)
                if CATransform3DIsIdentity(before) != CATransform3DIsIdentity(layer.transform) {
                    coverTransformChanged()
                }
                presenter?.owners.transformChanged(self)
            }
        }
        // Flying scaled whole in its clip (LLP 1013.000 D4.4): the flight's
        // scale only, so its layer's transform animations come off until it
        // lands. UIKit's anchor is CSS's centre already, so the answer moves
        // nothing here. A view flying on after its exit released it holds no
        // animations, and marks nothing for its id.
        let flight = flightLook?.scale
        _ = presenter?.boxAnimations.playsTransform(id, flying: flight != nil && presenter?.views[id] === self, clock: presenter?.session?.clock)
        if flightLook != nil { stopPressEase() }
        if let s = flight {
            transform = CGAffineTransform(scaleX: s, y: s)
            return
        }
        // CSS's individual transforms: translate, then rotate, then scale,
        // then the `transform` list (CSS Transforms 2 §6.1), about
        // `transform-origin` — offset from the centre, UIKit's anchor; a
        // press folds into the scale.
        // Outermost, a layout transition's offset; its size is the surface's
        // alone (`Surface.swift`, LLP 1063).
        let s = CGPoint(x: scale.x * pressModelFactor, y: scale.y * pressModelFactor)
        let m = transformMatrix
        let hasOwnAffine = translate != .zero || rotate != 0 || s.x != 1 || s.y != 1 || !m.isIdentity
        let inSpace = standsInSpace
        let d: CGPoint
        if hasOwnAffine || inSpace || press.easedAbout != nil {
            let o = transformOriginPoint
            d = CGPoint(x: o.x - bounds.midX, y: o.y - bounds.midY)
        } else {
            d = .zero
        }
        followPressEase(about: d)
        let outer = hostPlacement
        if inSpace, let space = spaceTransform(origin: d, scale: s, list: m) {
            // A 3D rotation or a z translation (LLP 1077 D8): the layer's own
            // transform, the view's affine one left at identity.
            if transform != .identity { transform = .identity }
            if CATransform3DIsIdentity(layer.transform) { Self.textGeometry &+= 1 } // as `transform`'s (TextIndexIOS.swift)
            layer.transform = CATransform3DConcat(space, CATransform3DMakeAffineTransform(outer))
            return
        }
        let next: CGAffineTransform
        if hasOwnAffine {
            var own = CGAffineTransform(translationX: translate.x + d.x, y: translate.y + d.y).rotated(by: rotate * .pi / 180).scaledBy(x: s.x, y: s.y)
            if !m.isIdentity { own = m.concatenating(own) }
            own = own.translatedBy(x: -d.x, y: -d.y)
            next = outer.isIdentity ? own : own.concatenating(outer)
        } else {
            next = outer
        }
        if !CATransform3DIsIdentity(layer.transform) || transform != next {
            transform = next
        }
    }
    /// Where the host moves the box beyond its layout and its own CSS
    /// transform: a layout transition's offset, a sticky box's scroll offset
    /// (LLP 1083), a keyboard toolbar's lift, a top control bar's pull and a context preview's projection.
    var hostPlacement: CGAffineTransform {
        let tx = layoutOffset.x + stickyOffset.x
        let ty = layoutOffset.y - keyboardLift + stickyOffset.y + controlBarPull
        let placed = (tx == 0 && ty == 0) ? contextTransform
            : (contextTransform.isIdentity ? CGAffineTransform(translationX: tx, y: ty) : CGAffineTransform(translationX: tx, y: ty).concatenating(contextTransform))
        // A zoomable scroller's child, scaled about its box's top left and
        // moved to where its zoom centres it (`ScrollZoomIOS.swift`); UIKit
        // scales about the centre.
        let z = zoomFactor, shift = zoomShift
        guard z != 1 || shift != .zero else { return placed }
        return placed.concatenating(CGAffineTransform(a: z, b: 0, c: 0, d: z, tx: (z - 1) * bounds.midX + shift.x, ty: (z - 1) * bounds.midY + shift.y))
    }
    /// The border box in `viewport`'s visible space as an open top-layer box
    /// is told to the runner: before its own transform, which the runner
    /// applies, and after the host's placement, which the runner cannot know.
    /// UIKit transforms a view about its center.
    package func topLayerFrame(in viewport: UIScrollView, containingBlock: CGRect? = nil) -> CGRect {
        guard let parent = superview else { return .zero }
        let box = (containingBlock ?? laidOutBox)
            .offsetBy(dx: -bounds.midX, dy: -bounds.midY)
            .applying(hostPlacement).offsetBy(dx: center.x, dy: center.y)
        return NativeGeometry.convert(box, from: parent, to: viewport).offsetBy(dx: -viewport.pageOrigin.x, dy: -viewport.pageOrigin.y)
    }
    /// Whether a touch is inside the hit area as it stands unpressed. The pressed
    /// box is smaller, so testing against it would release a finger resting
    /// between the two edges, which re-grows the box under it, which presses
    /// again: a flicker. The unpressed point is the pressed one scaled back
    /// out about the origin.
    /// Whether this node's own transform cannot invert onto its plane
    /// (zero scale, singular `transform` list, or non-invertible 3D projection).
    var isSingularTransformLayer: Bool {
        if hasSingularTransform { return true }
        let matrix = layer.transform
        if CATransform3DIsAffine(matrix) {
            return matrix.m11 * matrix.m22 - matrix.m12 * matrix.m21 == 0
        }
        return plane.map { NodeView.invert($0) == nil } == true
    }

    func pressInside(_ touch: UITouch) -> Bool { pressInside(at: touch.location(in: nil)) }
    /// The same for a point in the window (the agent's recognized finger).
    func pressInside(at windowPoint: CGPoint) -> Bool {
        if isSingularTransformLayer { return false }
        if window != nil {
            let p0 = convert(CGPoint.zero, to: nil), px = convert(CGPoint(x: 1, y: 0), to: nil), py = convert(CGPoint(x: 0, y: 1), to: nil)
            let ux = px.x - p0.x, uy = px.y - p0.y, vx = py.x - p0.x, vy = py.y - p0.y
            let det = ux * vy - uy * vx
            let scale = ux * ux + uy * uy + vx * vx + vy * vy
            guard det.isFinite, scale.isFinite, abs(det) > 0, abs(det) > 1e-12 * scale else { return false }
        }
        return hitBounds.contains(local(windowPoint).applying(Self.pressScale(pressModelFactor, about: transformOriginPoint, through: transformMatrix)))
    }
    #else
    /// The one place the layer's anchor moves. Core Animation's transform
    /// animations replace the layer's translate, rotate and scale about its
    /// anchor, so while it plays them the anchor is CSS's centre; otherwise
    /// it is AppKit's top left, which a flight's scale turns about too. The
    /// position moves with it so the untransformed box stays put, and the
    /// `perspective` the layer may hold for its children, which is about
    /// its anchor, is placed again. Layout can reset the anchor, so each
    /// placement restores it.
    private func anchorLayer(centre: Bool) {
        guard let layer else { return }
        let anchor = centre ? CGPoint(x: 0.5, y: 0.5) : .zero
        guard layer.anchorPoint != anchor else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer.position = CGPoint(x: layer.position.x + (anchor.x - layer.anchorPoint.x) * layer.bounds.width,
                                 y: layer.position.y + (anchor.y - layer.anchorPoint.y) * layer.bounds.height)
        layer.anchorPoint = anchor
        applyPerspective()
        CATransaction.commit()
    }

    /// Every write of the layer's transform comes here, which also decides
    /// its anchor and whether its transform animations play: a flight's
    /// scale takes them off until it lands. A view flying on after its exit
    /// released it holds no animations, and marks nothing for its id.
    package func applyTransform() {
        #if EXACT_AGENT
        // A read holds its held motion on the layer until it puts the model back (`CALayer.showsHeldMotion`), and
        // `draw(_:)` calls this in the display the read's write asks for.
        guard layer?.showsHeldMotion != true else { return }
        #endif
        // Plain untransformed views need no layer transform, anchor, or glass work on every draw or layout.
        if !hasAppliedTransform,
           flightLook?.scale == nil, glassGeometry == nil, glassFollower == nil,
           materialView == nil, backdropOperations.isEmpty, web == nil,
           translatePx == .zero, translatePercent == .zero,
           layoutOffset == .zero, layoutResize == .zero,
           scale == CGPoint(x: 1, y: 1), rotate == 0,
           pressFactor == 1, !isNativeButton,
           pressPaint.shift.from == 0, pressPaint.shift.to == 0, !pressPaint.shift.moves,
           stickyOffset == .zero, arrangeShift == .zero,
           listMatrix == nil, frameGeometryTransform == nil, !layerOwnsTransform,
           !standsInSpace,
           presenter?.glassGroups.groups.count ?? 0 == 0,
           presenter?.subsystemTracked.contains(id) != true,
           presenter?.reorders.lifts(id) != true {
            return
        }
        hasAppliedTransform = true
        let flying = flightLook?.scale != nil && presenter?.views[id] === self
        routeGlassTransform()
        let ownsTransform = presenter?.boxAnimations.playsTransform(id, flying: flying, clock: presenter?.session?.clock) == true
        layerOwnsTransform = ownsTransform
        anchorLayer(centre: ownsTransform)
        defer { refreshPressTranslation() }
        defer { overflowClipGeometryChanged() }
        let before = layer?.transform ?? CATransform3DIdentity
        defer {
            let after = layer?.transform ?? CATransform3DIdentity
            if !CATransform3DEqualToTransform(before, after) {
                if backdropStand != nil { followBackdropStand() }
                if let layer, let picture = boxFilter?.picture, picture.superlayer != nil, picture.superlayer !== layer {
                    CATransaction.begin(); CATransaction.setDisableActions(true)
                    if picture.anchorPoint != layer.anchorPoint { picture.anchorPoint = layer.anchorPoint }
                    if picture.position != layer.position { picture.position = layer.position }
                    if !CATransform3DEqualToTransform(picture.transform, after) { picture.transform = after }
                    CATransaction.commit()
                }
                ImageLink.pixelated?.refresh(under: self)
                if CATransform3DIsIdentity(before) != CATransform3DIsIdentity(after) { coverTransformChanged() }
                presenter?.ownerTerms.transformChanged(self)
                presenter?.titleBarRegions.geometryChanged()
                if let groups = presenter?.glassGroups, groups.groups.count > 0 {
                    for node in groups.glass.allObjects where node !== self && node.isDescendant(of: self) {
                        node.applyTransform()
                    }
                }
            }
        }
        // A backdrop mirrors its box as the transform moves and scales it.
        defer { if !backdropOperations.isEmpty { applyBackdrop() } }
        // A frame's web view takes its scale by geometry (`FrameScaleMac.swift`).
        defer { if web != nil { placeWeb() } }
        // A grouped glass takes the transform by geometry (`GlassGeometryMac.swift`).
        defer { if materialView != nil { sizeMaterial() } }
        // Flying scaled whole in its clip (LLP 1013.000 D4.4): the flight's
        // scale only, about the layer's origin, the clip's top left.
        if let s = flightLook?.scale {
            layer?.setAffineTransform(CGAffineTransform(scaleX: s, y: s))
            return
        }
        // A lifted Arrange row moves by its frame: AppKit paints and culls a
        // view where its frame is, never where its layer was moved. So does
        // a sticky box by its scroll offset (LLP 1083).
        let lift = presenter?.reorders.lifts(id) == true ? translate : .zero
        let shift = CGPoint(x: lift.x + stickyOffset.x, y: lift.y + stickyOffset.y)
        if shift != arrangeShift {
            // Recorded first: moving the frame can lay the view out again,
            // which comes back here (now from `layout()`).
            let was = arrangeShift
            arrangeShift = shift
            setFrameOrigin(NSPoint(x: frame.minX - was.x + shift.x, y: frame.minY - was.y + shift.y))
            presenter?.titleBarRegions.geometryChanged()
        }
        // The layer turns about its own origin: move `transform-origin`
        // there, turn, move it back. A press folds into the scale.
        let anchor = layer?.anchorPoint ?? .zero
        let origin = transformOriginPoint
        let o = CGPoint(x: origin.x - (bounds.minX + bounds.width * anchor.x), y: origin.y - (bounds.minY + bounds.height * anchor.y))
        if glassGeometry != nil {
            applyGlassPress()
            return
        }
        glassCancelsAncestor = false
        let geometry = frameGeometryTransform != nil
        let s = geometry ? CGPoint(x: pressFactor, y: pressFactor) : CGPoint(x: scale.x * pressFactor, y: scale.y * pressFactor)
        // With a list, the holder's geometry also carries `translate` and `rotate`.
        let carried = geometry && listMatrix != nil
        let r = carried ? 0 : rotate
        let m = transformMatrix
        if let space = spaceTransform(origin: o, scale: s, list: m, shift: lift) {
            // A 3D rotation or a z translation (LLP 1077 D8).
            layer?.transform = CATransform3DConcat(space, CATransform3DMakeTranslation(layoutOffset.x, layoutOffset.y, 0))
            return
        }
        let moved = carried ? .zero : CGPoint(x: translate.x - lift.x, y: translate.y - lift.y)
        var t = CGAffineTransform(translationX: moved.x, y: moved.y)
        t = t.translatedBy(x: o.x, y: o.y).rotated(by: r * .pi / 180).scaledBy(x: s.x, y: s.y)
        if !m.isIdentity { t = m.concatenating(t) } // the `transform` list, after `scale`
        t = t.translatedBy(x: -o.x, y: -o.y)
        // Outermost, a layout transition's offset; its size is the surface's
        // alone (`Surface.swift`, LLP 1063).
        // Written when it differs: this runs at every display of the view, and at every rebinding of a list's row.
        let placed = t.concatenating(CGAffineTransform(translationX: layoutOffset.x, y: layoutOffset.y))
        if let layer, !CATransform3DIsAffine(layer.transform) || layer.affineTransform() != placed { layer.setAffineTransform(placed) }
    }
    /// Whether a window point is inside the box as it stands unpressed.
    /// `local` reaches a transformed box through its plane, the press
    /// included (`descend`), so the point is scaled back out as iOS's is —
    /// once. An untransformed box has no press in it to undo.
    func pressInside(_ windowPoint: NSPoint) -> Bool {
        if hasSingularTransform { return false }
        let f = plane == nil ? 1 : pressFactor
        var unpress = Self.pressScale(f, about: transformOriginPoint, through: transformMatrix)
        // A frame's press is on the layer, around the holder's geometry `g` (`FrameScaleMac.swift`).
        if let g = frameGeometryTransform, !g.isIdentity { unpress = g.concatenating(unpress).concatenating(g.inverted()) }
        return (rowBezelHitRect ?? hitBounds).contains(local(windowPoint).applying(unpress))
    }
    #endif
}

#if os(iOS)
/// The platform's press feedback (LLP 1115, which overrides LLP 1061's "UIKit
/// shows none" for iOS): a pressable node that is not a native control and
/// declares no feedback of its own dims while held, as a hand-built UIKit
/// screen's custom button (`UIButton` `.custom` dims its content) or a
/// SwiftUI plain-style button over a card does. It moves both ways as UIKit
/// animates a property change it is not told how to time (LLP 1061 D7
/// "Timing" item 2, `PlatformChange`), each edge from wherever the dim shows.
/// It rides on `pressed`, so it keeps UIKit's delayed touches: in a scroll
/// view a touch that becomes a pan never presses (`delaysContentTouches`),
/// and a pan that takes one already down cancels it, which lifts it. A quick
/// tap whose release comes before its press was presented lands dimmed and
/// lifts a frame later (item 3). The dim is one additive Core Animation on
/// `opacity` under key `"pressDim"`, never the model's alpha, so it composes
/// with every engine write and never stays behind. Every value stays in
/// `[depth, 0]`: Core Animation's render server drops positive additive opacity
/// contributions on an opaque layer, turning a separate hold + positive edge
/// into a 1-frame snap even while `presentation()?.opacity` eases in-process.
/// Each edge starts at transaction commit (`beginTime = 0`), so synchronous
/// push work on release never eats the ease or a quick tap's 1-frame hold.
/// Being a dissolve, not motion, it is what Reduce Motion keeps (HIG, Motion).
/// The Mac shows AppKit's own pressed effect, which is no dim (LLP 1115.000
/// D6, Mac/PressLookMac.swift); tvOS nothing: its focus is the feedback.
extension NodeView {
    /// The opacity a dimmed node shows, as a fraction of its own: UIKit's
    /// custom-button dim and SwiftUI's plain-style press sit near here.
    static let dimmedOpacity: Float = 0.65

    /// Whether the author left this node's press to the platform: a node
    /// the host presses (a `press` handler, a link's `href` or a custom
    /// invoker's visual contact), with no pressed look written (a
    /// `-exact-press-scale` or pressed paint, any value, 1 included, is the
    /// author's: `authorsPress`) and no `pointerdown` or `pointerup` of its
    /// own (the author paints its pressed state). A native button is UIKit's
    /// own and never comes here. A list's row then shows its cell's ground.
    package var platformOwnsPress: Bool {
        !authorsPress && !isNativeButton && !isSurfaceControl
            && (handlers.contains("press") || defaultLink != nil || pressContact?.invokerLook == true || overlayHoldsPress)
            && !handlers.contains("pointerdown") && !handlers.contains("pointerup")
    }

    /// Whether a press shows the platform's dim: one the platform owns
    /// (`platformOwnsPress`), unless the node is a scrim covering the window
    /// (a backdrop that closes a sheet shows nothing in UIKit).
    package var platformPressDims: Bool {
        guard platformOwnsPress else { return false }
        if let w = window {
            let r = convert(bounds, to: w)
            if r.width >= w.bounds.width, r.height >= w.bounds.height * 0.9 { return false }
        }
        return true
    }

    private var dimBaseOpacity: Float {
        min(1, max(0, pressPaint.lookOpacity ?? ownOpacity)) * min(1, max(0, filterOpacityFactor))
    }

    private var dimOpacityDepth: Float {
        let base = dimBaseOpacity
        return base > 0 ? -base * (1 - Self.dimmedOpacity) : 0
    }

    private var layerModelOpacity: Float {
        layer.opacity + ((layer.animation(forKey: "lookOpacity") as? CABasicAnimation)?.toValue as? Float ?? 0)
    }

    /// The node's opacity changed under a dim: return at once when the depth
    /// is unchanged, else re-aim `"pressDim"` from the shown dim (measured
    /// against the old base and scaled by `depth / old`) toward `depth` while
    /// pressed or zero while lifting. A quick tap's one-frame hold may lift
    /// early if the depth changes inside that frame.
    func refreshDimOpacity() {
        guard press.dimmedAt != nil || (press.hasDim && layer.animation(forKey: "pressDim") != nil) else { return }
        let depth = dimOpacityDepth
        let old = press.dimDepth
        guard abs(depth - old) >= 1e-6 else { return }
        let from: Float
        if old < 0, depth < 0 {
            let oldBase = (layer as? NodeLayer)?.drawnElsewhere == true ? layerModelOpacity : -old / (1 - Self.dimmedOpacity)
            from = shownDim(old, base: oldBase) * (depth / old)
        } else {
            from = 0
        }
        press.hasDim = true
        addDim(from: from, to: press.dimmedAt != nil ? depth : 0, depth: depth)
    }

    /// Dim (`down`) or lift it. `instantly` lands the dim or drops it without moving.
    package func dimPress(_ down: Bool, instantly: Bool = false) {
        if !down && press.dimmedAt == nil && !press.hasDim { return }
        let now = CACurrentMediaTime()
        let depth = dimOpacityDepth
        if down {
            guard press.dimmedAt == nil else { return }
            let from = shownDim(depth, base: layerModelOpacity)
            press.dimmedAt = now
            press.hasDim = true
            addDim(from: from, to: depth, depth: depth, instantly: instantly)
            return
        }
        guard press.dimmedAt != nil else {
            if instantly {
                layer.removeAnimation(forKey: "pressDim")
                press.hasDim = false
                press.dimDepth = 0
            }
            return
        }
        press.dimmedAt = nil
        // A view taken for another node or flying, and the agent's clock, drop the dim at once (items 4, 5).
        if instantly || ExactEnv.agentFreezes {
            layer.removeAnimation(forKey: "pressDim")
            press.hasDim = false
            press.dimDepth = 0
            return
        }
        // Released before the press showed on screen: land dimmed a frame after commit, then lift (item 3).
        let from = shownDim(depth, base: layerModelOpacity)
        if abs(from) < 1e-4 {
            addDim(from: depth, to: 0, depth: depth, after: PressFeedback.unseen)
        } else {
            addDim(from: from, to: 0, depth: depth)
        }
    }

    /// One additive opacity edge under `"pressDim"`, held while `to < 0` and
    /// removed on completion when lifting. With `instantly`, under the agent's
    /// clock, or without a platform curve, it lands at `to`.
    private func addDim(from: Float, to: Float, depth: Float, after delay: CFTimeInterval = 0, instantly: Bool = false) {
        let hold = to < 0
        if !hold, abs(from) < 1e-4 {
            layer.removeAnimation(forKey: "pressDim")
            press.hasDim = false
            press.dimDepth = 0
            return
        }
        press.dimDepth = depth
        guard !instantly, !ExactEnv.agentFreezes, delay > 0 || abs(from - to) >= 1e-4, let edge = PlatformChange.animation() else {
            if hold {
                let still = CABasicAnimation(keyPath: "opacity")
                still.isAdditive = true
                still.fromValue = to
                still.toValue = to
                still.duration = .greatestFiniteMagnitude
                still.isRemovedOnCompletion = false
                still.fillMode = .both
                layer.add(still, forKey: "pressDim")
            } else {
                layer.removeAnimation(forKey: "pressDim")
                press.hasDim = false
                press.dimDepth = 0
            }
            return
        }
        edge.keyPath = "opacity"
        edge.isAdditive = true
        edge.fromValue = from
        edge.toValue = to
        edge.beginTime = delay
        edge.fillMode = .both
        edge.isRemovedOnCompletion = !hold && delay == 0
        if delay > 0 {
            let group = CAAnimationGroup()
            group.animations = [edge]
            group.duration = delay + edge.duration
            group.fillMode = .backwards
            group.isRemovedOnCompletion = true
            layer.add(group, forKey: "pressDim")
        } else {
            layer.add(edge, forKey: "pressDim")
        }
    }

    /// Current additive dim offset from the presentation layer, clamped to
    /// `[depth, 0]`; a concurrent CSS opacity animation is bounded by the clamp.
    private func shownDim(_ depth: Float, base: Float) -> Float {
        guard press.hasDim, layer.animation(forKey: "pressDim") != nil, let pres = layer.presentation() else { return 0 }
        return max(depth, min(0, pres.opacity - base))
    }
}

/// UIKit's animation for a property change it is not told how to time (LLP
/// 1061 D7 "Timing" item 2): what `UIView.animate` with every timing argument
/// at its default adds for a detached view's `alpha`, read once and copied
/// for each use. It follows the SDK the host is built with. While UIKit adds
/// none (animations are off) the read is not kept, and callers land at once.
@MainActor
enum PlatformChange {
    private static var read: CABasicAnimation?

    static func animation() -> CABasicAnimation? {
        if read == nil {
            let probe = UIView()
            UIView.animate(animations: { probe.alpha = 0 })
            read = (probe.layer.animationKeys() ?? []).lazy
                .compactMap { probe.layer.animation(forKey: $0) as? CABasicAnimation }
                .first { $0.keyPath == "opacity" }
            probe.layer.removeAllAnimations()
        }
        guard let copy = read?.copy() as? CABasicAnimation else { return nil }
        copy.delegate = nil
        copy.isRemovedOnCompletion = true
        copy.byValue = nil
        copy.timeOffset = 0
        return copy
    }
}
#endif

#if os(macOS)
/// Frames for presses in flight (macOS; iOS eases on the render server,
/// `easePress`): one display link for every session, alive only while some
/// press is still easing, at the panel's full rate so a press as short as
/// D2's 120 ms reads as motion on ProMotion (LLP 1061 D4).
final class PressClock {
    static let shared = PressClock()
    private let windows = NSMapTable<NSWindow, WindowPressClock>.weakToStrongObjects()
    func run(_ view: NodeView) {
        guard let window = view.window else { return }
        let clock = windows.object(forKey: window) ?? WindowPressClock(window: window, closed: { [weak self, weak window] in
            if let window { self?.windows.removeObject(forKey: window) }
        })
        windows.setObject(clock, forKey: window)
        clock.run(view)
    }
    static func rate(maximum: Int) -> CAFrameRateRange {
        let maximum = Float(max(1, maximum))
        return CAFrameRateRange(minimum: min(80, maximum), maximum: maximum, preferred: maximum)
    }
}

/// Each window follows its own display; another window's 60 Hz screen cannot cap it.
private final class WindowPressClock: NSObject {
    private weak var window: NSWindow?
    private var link: CADisplayLink?
    private let views = NSHashTable<NodeView>.weakObjects()
    private var observers: [NSObjectProtocol] = []
    init(window: NSWindow, closed: @escaping () -> Void) {
        self.window = window
        super.init()
        observers.append(NotificationCenter.default.addObserver(forName: NSWindow.didChangeScreenNotification, object: window, queue: .main) { [weak self] _ in self?.updateRate() })
        observers.append(NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: window, queue: .main) { [weak self] _ in self?.stop(); closed() })
    }
    func run(_ view: NodeView) {
        views.add(view)
        guard link == nil, let window else { return }
        let link = window.displayLink(target: self, selector: #selector(tick(_:)))
        self.link = link
        updateRate()
        link.add(to: .main, forMode: .common)
    }
    private func updateRate() { link?.preferredFrameRateRange = PressClock.rate(maximum: window?.screen?.maximumFramesPerSecond ?? 60) }
    private func stop() {
        link?.invalidate(); link = nil
        for view in views.allObjects { view.press = PressFeedback(); view.applyTransform() }
        views.removeAllObjects()
    }
    @objc private func tick(_ link: CADisplayLink) {
        let now = CACurrentMediaTime()
        for view in views.allObjects {
            if view.window !== window { views.remove(view); view.press = PressFeedback(); view.applyTransform(); continue }
            if view.press.settled(at: now) {
                views.remove(view)
                if view.press.to == 1 { view.press = PressFeedback() }
            }
            view.applyTransform()
        }
        if views.allObjects.isEmpty { link.invalidate(); self.link = nil }
    }
    deinit { link?.invalidate(); observers.forEach(NotificationCenter.default.removeObserver) }
}
#endif
