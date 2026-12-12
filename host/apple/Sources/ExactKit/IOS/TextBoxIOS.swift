#if os(iOS) || os(tvOS)
import UIKit

/// UIKit animates a paragraph's box as it does a label's frame. During a
/// resize the travelling clip holds the existing ink until paint arrives.
/// The same words then dissolve whole as the box moves
/// (LLP 1008 §3, "A paragraph UIKit resizes").
final class TextBoxLayer: BoxPartLayer {
    /// The layer that clips the paragraph's ink and cast together.
    var lines: CALayer?
    /// The layer where the render server dissolves two pictures of the ink and cast.
    var inks: CALayer?
    private var incoming: CALayer?
    var paintLayer: CALayer? { incoming ?? inks }
    var isResizingOrDissolving: Bool { !resizes.isEmpty || incoming != nil }
    var isClippingOrDissolving: Bool { lines?.masksToBounds == true || incoming != nil }

    /// The stop delegate of each mirrored resize, keyed by UIKit's animation key.
    private var resizes: [String: ResizeEnd] = [:]
    private var placedBox = CGRect.zero, shownInk = CGRect.null, paintedSize = CGSize.zero
    private var resizeStart: (box: CGRect, ink: CGRect, outsetLimit: CGSize?, reversedBeforePaint: Bool)?

    func placeLines(around ink: CGRect, paintedFor size: CGSize) {
        (placedBox, shownInk, paintedSize) = (bounds, ink, size)
        layoutClip()
    }

    /// When a resize boxes bare ink in this commit, only that ink has a presented picture.
    func canDissolveFromInk(_ ink: CoverageLayer) -> Bool {
        !resizes.isEmpty && incoming == nil && inks?.presentation() == nil && ink.presentation() != nil
            && resizeStart?.reversedBeforePaint != true && ink.mask == nil
            && lines?.presentation()?.masksToBounds != true
    }

    /// New pixels in the box, in the transaction that shows them. The same
    /// words (whatever their lines, fit or style) while UIKit resizes the box
    /// fade in over the pixels shown before; other words, or no resize, show
    /// at once and end any fade.
    func showNewPixels(sameWords: Bool, outgoingInk: CoverageLayer? = nil) {
        let reversedBeforePaint = resizeStart?.reversedBeforePaint == true
        resizeStart?.reversedBeforePaint = false
        guard let paintLayer else { return }
        guard sameWords, let (resize, begin) = followedResize() else {
            endDissolves()
            lines?.masksToBounds = !resizes.isEmpty
            return
        }
        // A transition dissolves one picture into the other, where two layers
        // fading would dim the words both share to three quarters halfway
        let fade = CATransition()
        fade.type = .fade
        let spring = resize is CASpringAnimation
        fade.duration = resize.duration
        fade.timingFunction = resize.timingFunction
        if spring {
            // A 120 ms ease-out reaches 95% in 99 ms on the box's clock,
            // matching SwiftUI's measured rewrap on the Duo
            let elapsed = resize.speed == 0 ? resize.duration : resize.duration / Double(abs(resize.speed))
            fade.duration = min(elapsed, 0.12)
            fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
        }
        if resize.speed > 0 {
            fade.beginTime = begin
            fade.fillMode = .backwards
            if spring {
                // A delay still holds the old wrap. A running spring starts fading with the paint.
                if begin <= convertTime(CACurrentMediaTime(), from: nil) { fade.beginTime = 0 }
            } else {
                fade.speed = resize.speed
                fade.timeOffset = resize.timeOffset
            }
        }
        let takesClippedPicture = reversedBeforePaint || (spring && lines?.presentation()?.masksToBounds == true)
        let dissolve = takesClippedPicture ? self : paintLayer
        CATransaction.begin()
        CATransaction.setCompletionBlock { [weak self] in self?.dissolveDidEnd() }
        dissolve.add(fade, forKey: kCATransition)
        // Put the live paint in a child so another repaint can fade without
        // replacing this transition's outgoing contribution
        let next = InkLayer()
        let paint = paintLayer.sublayers ?? []
        if let outgoingInk, let lines, let inks {
            // The new wrapper has no previous frame for Core Animation to capture.
            // Give the outgoing backing store the matching fade beside it.
            lines.insertSublayer(outgoingInk, below: inks)
            let opacity = CABasicAnimation(keyPath: "opacity")
            opacity.fromValue = 1
            opacity.toValue = 0
            opacity.duration = fade.duration
            opacity.timingFunction = fade.timingFunction
            opacity.beginTime = fade.beginTime
            opacity.speed = fade.speed
            opacity.timeOffset = fade.timeOffset
            opacity.fillMode = fade.fillMode
            outgoingInk.opacity = 0
            outgoingInk.add(opacity, forKey: "opacity")
        }
        paintLayer.addSublayer(next)
        for layer in paint where layer !== outgoingInk { next.addSublayer(layer) }
        incoming = next
        lines?.masksToBounds = false
        CATransaction.commit()
    }

    private func dissolveDidEnd() {
        guard let incoming, let inks else { return }
        if let outgoing = lines?.sublayers?.first as? CoverageLayer, outgoing.animation(forKey: "opacity") == nil {
            outgoing.removeFromSuperlayer()
        }
        var layer = incoming
        // Discard finished wrappers as newer paints arrive, even if dissolves
        // overlap for the entire resize
        while let parent = layer.superlayer, parent !== inks {
            if parent.animation(forKey: kCATransition) == nil, let host = parent.superlayer {
                host.addSublayer(layer)
                parent.removeFromSuperlayer()
            } else {
                layer = parent
            }
        }
        guard layer === incoming, inks.animation(forKey: kCATransition) == nil,
              animation(forKey: kCATransition) == nil else { return }
        endDissolves()
        lines?.masksToBounds = !resizes.isEmpty && paintedSize != bounds.size
    }

    private func endDissolves() {
        guard let incoming, let inks else { return }
        self.incoming = nil
        (lines?.sublayers?.first as? CoverageLayer)?.removeFromSuperlayer()
        super.removeAnimation(forKey: kCATransition)
        inks.removeAnimation(forKey: kCATransition)
        let dissolve = inks.sublayers?.first
        for layer in incoming.sublayers ?? [] { inks.addSublayer(layer) }
        dissolve?.removeFromSuperlayer()
    }

    /// The resize a fade follows (one UIKit holds paused, else the one that
    /// ends last) and when it begins on this layer's clock: 0 for one that
    /// begins as Core Animation commits it. UIKit adds a resize with a begin
    /// time counted from its commit in the display's time (0, a delay, or a
    /// retime's start in the past), and the commit makes it the layer's own.
    private func followedResize() -> (CAAnimation, begin: CFTimeInterval)? {
        let now = CACurrentMediaTime()
        var last: (resize: CAAnimation, begin: CFTimeInterval, end: CFTimeInterval)?
        for (key, ending) in resizes {
            guard let resize = animation(forKey: key) else { continue }
            let committed = resize.beginTime != ending.added
            let begin = committed || resize.beginTime == 0 ? resize.beginTime : convertTime(now + resize.beginTime, from: nil)
            if resize.speed == 0 { return (resize, begin) }
            let speed = CFTimeInterval(resize.speed), start = begin == 0 ? convertTime(now, from: nil) : begin
            let end = start + (speed > 0 ? resize.duration - resize.timeOffset : resize.timeOffset) / abs(speed)
            if last.map({ $0.end < end }) ?? true { last = (resize, begin, end) }
        }
        return last.map { ($0.resize, $0.begin) }
    }

    /// The top and left stay fixed and enclose the shown ink. The right and
    /// bottom travel with the box, keeping the larger of the ink's overflow
    /// past its painted box and the overflow shared with the ink visible
    /// just before the latest size change, measured against the smallest
    /// box the resizes then on it could still show.
    private func layoutClip() {
        guard let lines else { return }
        let box = bounds
        let ink = shownInk.isNull ? box : shownInk
        var right = shownInk.isNull ? 0 : max(0, ink.maxX - paintedSize.width)
        var bottom = shownInk.isNull ? 0 : max(0, ink.maxY - paintedSize.height)
        if let start = resizeStart {
            let shared = start.ink.intersection(shownInk)
            if !shared.isEmpty {
                right = max(right, min(shared.maxX - start.box.maxX, start.outsetLimit?.width ?? .infinity))
                bottom = max(bottom, min(shared.maxY - start.box.maxY, start.outsetLimit?.height ?? .infinity))
            }
        }
        let x = min(box.minX, ink.minX), y = min(box.minY, ink.minY)
        let clip = CGRect(x: x, y: y, width: box.maxX + right - x, height: box.maxY + bottom - y)
        if lines.position != clip.origin { lines.position = clip.origin }
        if lines.bounds != clip { lines.bounds = clip }
    }

    override func add(_ anim: CAAnimation, forKey key: String?) {
        guard let key, let lines, let size = anim as? CAPropertyAnimation,
              size.keyPath == "bounds.size", size.isAdditive else {
            super.add(anim, forKey: key)
            if let key { removeResize(forKey: key) }
            return
        }
        let changesDestination = placedBox.size != bounds.size
        if changesDestination {
            if resizes.isEmpty {
                resizeStart = (placedBox, shownInk, nil, false)
            } else if let shown = presentation()?.bounds, let clip = lines.presentation() {
                // A resize still narrowing the box can take it as far as the size it was last laid out at.
                let size = CGSize(width: min(shown.width, placedBox.width), height: min(shown.height, placedBox.height))
                // Carry existing outsets across the turn without counting ink the box still covers
                let frame = clip.frame
                let outsetLimit = CGSize(width: max(0, frame.maxX - shown.maxX), height: max(0, frame.maxY - shown.maxY))
                // The next publication releases this choice, even if the box retargets again first
                let returnsTowardPaint = (bounds.width - placedBox.width) * (paintedSize.width - placedBox.width) > 0
                    || (bounds.height - placedBox.height) * (paintedSize.height - placedBox.height) > 0
                let reversedBeforePaint = resizeStart?.reversedBeforePaint == true
                    || (incoming == nil && clip.masksToBounds && returnsTowardPaint)
                resizeStart = (CGRect(origin: shown.origin, size: size), shownInk.intersection(frame), outsetLimit, reversedBeforePaint)
            }
            // With no presentation copy, no frame has shown the earlier change: its start stands.
        }
        if incoming == nil, changesDestination || resizes.isEmpty { lines.masksToBounds = true }
        super.add(anim, forKey: key)
        mirrorResize(size, forKey: key, on: lines, added: size.beginTime)
        layoutClip()
    }

    private func mirrorResize(_ size: CAPropertyAnimation, forKey key: String, on lines: CALayer, added: CFTimeInterval?) {
        // The same size delta applies to the clip, even if a worker changes
        // its outsets later. UIKit supplies new copies when it retimes the box.
        let copy = size.copy() as! CAPropertyAnimation
        let ending = ResizeEnd(box: self, key: key, added: added)
        resizes[key] = ending
        copy.delegate = ending
        lines.add(copy, forKey: key)
    }

    override func removeAnimation(forKey key: String) {
        super.removeAnimation(forKey: key)
        removeResize(forKey: key)
    }

    override func removeAllAnimations() {
        super.removeAllAnimations()
        resizes.removeAll()
        resizeStart = nil
        lines?.removeAllAnimations()
        endDissolves()
        lines?.masksToBounds = false
    }

    func reset() {
        removeAllAnimations()
        placeLines(around: .null, paintedFor: .zero)
    }

    private func removeResize(forKey key: String) {
        guard resizes.removeValue(forKey: key) != nil else { return }
        lines?.removeAnimation(forKey: key)
        if resizes.isEmpty {
            resizeStart = nil
            endDissolves()
            lines?.masksToBounds = false
        }
    }

    /// UIKit keeps ownership of its original animation's delegate.
    private final class ResizeEnd: NSObject, CAAnimationDelegate {
        weak var box: TextBoxLayer?
        let key: String
        /// The resize's begin time as UIKit added it, counted from its commit;
        /// nil for one mirrored again after its commit.
        let added: CFTimeInterval?

        init(box: TextBoxLayer, key: String, added: CFTimeInterval?) {
            self.box = box
            self.key = key
            self.added = added
        }

        func animationDidStop(_ anim: CAAnimation, finished: Bool) {
            // UIKit can replace a copy under the same key before it reports its stop.
            guard let box, box.resizes[key] === self else { return }
            guard let lines = box.lines, let size = box.animation(forKey: key) as? CAPropertyAnimation,
                  size.keyPath == "bounds.size", size.isAdditive else {
                box.removeResize(forKey: key)
                return
            }
            if finished, !anim.isRemovedOnCompletion, lines.animation(forKey: key)?.delegate === self { return }
            box.mirrorResize(size, forKey: key, on: lines, added: nil)
        }
    }
}

extension Spec {
    /// Whether `other` paints the same words, whatever their lines, fit or style.
    func sameWords(as other: Spec) -> Bool {
        runs.lazy.flatMap(\.text.utf16).elementsEqual(other.runs.lazy.flatMap(\.text.utf16))
    }
}
#endif
