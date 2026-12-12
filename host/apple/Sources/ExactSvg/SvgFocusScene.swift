// Shape-following focus ring, per-shape geometry, and interactive element
// metadata for Apple SVG scenes (LLP 1055.000 D17).
import CoreGraphics
import Foundation
import QuartzCore
import ExactCore
import ExactKit

/// Sibling overlay mounted on the `svg` host layer above `SvgScene.root` so the
/// focus indicator strokes in CSS pixels (unscaled by `viewBox`) without
/// interfering with `content.sublayers` or hit testing.
final class SvgFocusOverlay {
    private static let srgb = CGColorSpace(name: CGColorSpace.sRGB)!
    private static let lightHalo = CGColor(colorSpace: srgb, components: [1, 1, 1, 0.86])!
    private static let darkHalo = CGColor(colorSpace: srgb, components: [0, 0, 0, 0.86])!
    private static let fallbackAccent = CGColor(colorSpace: srgb, components: [0.0, 0.478, 1.0, 1.0])!

    let container = CALayer()
    let halo = CAShapeLayer()
    let stroke = CAShapeLayer()
    var target: UInt32?
    var dark = false
    var accent: CGColor?

    init() {
        let silent: [String: any CAAction] = [
            "bounds": NSNull(), "position": NSNull(), "path": NSNull(),
            "strokeColor": NSNull(), "lineWidth": NSNull(), "sublayers": NSNull(),
            "hidden": NSNull(), "masksToBounds": NSNull(), "zPosition": NSNull(),
        ]
        container.actions = silent
        container.anchorPoint = .zero
        container.zPosition = 1000
        container.name = "exact-svg-focus"

        #if os(tvOS)
        let haloWidth: CGFloat = 6
        let strokeWidth: CGFloat = 3
        #else
        let haloWidth: CGFloat = 4
        let strokeWidth: CGFloat = 2
        #endif
        for (layer, width) in [(halo, haloWidth), (stroke, strokeWidth)] {
            layer.actions = silent
            layer.anchorPoint = .zero
            layer.fillColor = nil
            layer.lineWidth = width
            layer.lineCap = .round
            layer.lineJoin = .round
            container.addSublayer(layer)
        }
    }

    func hide(clearTarget: Bool) {
        if clearTarget {
            target = nil
            accent = nil
        }
        halo.path = nil
        stroke.path = nil
        container.removeFromSuperlayer()
    }

    func update(path: CGPath, host: CALayer, root: CALayer, clipped: Bool) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        container.bounds = root.bounds
        container.position = root.position
        container.masksToBounds = clipped
        halo.strokeColor = dark ? Self.darkHalo : Self.lightHalo
        stroke.strokeColor = accent ?? Self.fallbackAccent
        halo.path = path
        stroke.path = path
        if container.superlayer !== host {
            host.addSublayer(container)
        }
    }
}

extension SvgScene {
    /// Record interactive metadata for a non-shadow element during `attach`.
    func recordInteractiveItem(uid: Int, element e: [String: Any], isText: Bool, seen: inout Set<UInt32>) {
        let press = e["h"] != nil
        let hearsFocus = e["fc"] != nil
        let hearsBlur = e["blh"] != nil
        let tabIndex = (e["ti"] as? NSNumber)?.intValue
        guard press || hearsFocus || hearsBlur || tabIndex != nil else { return }
        let nodeId = UInt32((e["n"] as? NSNumber)?.doubleValue ?? 0)
        guard nodeId != 0, seen.insert(nodeId).inserted else { return }
        let item = SvgInteractiveItem(
            node: nodeId,
            uid: uid,
            authoredId: e["eid"] as? String,
            testId: e["tid"] as? String,
            label: e["lb"] as? String ?? "",
            tabIndex: tabIndex,
            pressable: press,
            hearsFocus: hearsFocus,
            hearsBlur: hearsBlur,
            isText: isText
        )
        interactive.append(item)
        interactiveByNode[nodeId] = uid
    }

    /// Record pressable shapes from `OP_SVG_SIMPLE`.
    func recordSimpleInteractive(_ shapes: [SimpleSvgShape]) {
        interactive.removeAll(keepingCapacity: true)
        interactiveByNode.removeAll(keepingCapacity: true)
        var seen: Set<UInt32> = []
        for s in shapes where s.pressable && seen.insert(s.node).inserted {
            interactive.append(SvgInteractiveItem(
                node: s.node,
                uid: s.uid,
                authoredId: nil,
                testId: nil,
                label: "",
                tabIndex: nil,
                pressable: true,
                hearsFocus: false,
                hearsBlur: false,
                isText: false
            ))
            interactiveByNode[s.node] = s.uid
        }
    }

    /// Exact 2D affine transform mapping points from `from`'s local coordinates into `to`'s.
    static func affineTransform(from: CALayer, to: CALayer) -> CGAffineTransform {
        let o = to.convert(CGPoint(x: 0, y: 0), from: from)
        let x = to.convert(CGPoint(x: 1, y: 0), from: from)
        let y = to.convert(CGPoint(x: 0, y: 1), from: from)
        return CGAffineTransform(a: x.x - o.x, b: x.y - o.y, c: y.x - o.x, d: y.y - o.y, tx: o.x, ty: o.y)
    }

    /// Combined focus path of rendered SVG element `nodeId` in `root` (content-box CSS pixel) coordinates.
    func itemFocusPath(for nodeId: UInt32) -> CGPath? {
        guard !root.isHidden, let uid = interactiveByNode[nodeId], let layer = layers[uid], !layer.isHidden else {
            return nil
        }
        let combined = CGMutablePath()
        collectFocusPaths(from: layer, into: combined)
        return combined.isEmpty ? nil : combined
    }

    private func collectFocusPaths(from layer: CALayer, into out: CGMutablePath) {
        if layer.isHidden { return }
        let oid = ObjectIdentifier(layer)
        let mine = node[oid]
        if let mine, let content = filterShapes[mine.uid] ?? shadows[mine.uid]?.cast {
            collectFocusPaths(from: content, into: out)
            return
        }
        if let shape = layer as? CAShapeLayer, let path = shape.path, !path.isEmpty {
            var transform = Self.affineTransform(from: shape, to: root)
            if let mapped = path.copy(using: &transform) {
                out.addPath(mapped)
            }
            return
        }
        if let run = textRuns[oid], !run.cells.isEmpty {
            var transform = Self.affineTransform(from: layer, to: root)
            let box = run.cells.applying(transform)
            if !box.isNull, !box.isEmpty {
                out.addRoundedRect(in: box.insetBy(dx: -2, dy: -2), cornerWidth: 2, cornerHeight: 2)
            }
            return
        }
        let pic = mine.flatMap { pictures[$0.uid]?.layer }
        for sub in layer.sublayers ?? [] where sub !== layer.mask && sub !== pic {
            collectFocusPaths(from: sub, into: out)
        }
    }

    /// Transformed bounding box of rendered SVG element `nodeId` in the host view's coordinates.
    func itemBounds(for nodeId: UInt32) -> CGRect? {
        guard !root.isHidden, let uid = interactiveByNode[nodeId], let layer = layers[uid], !layer.isHidden else {
            return nil
        }
        var rect = itemExtentInRoot(from: layer)
        guard !rect.isNull else { return nil }
        if rect.width == 0 && rect.height > 0 {
            rect = CGRect(x: rect.minX - 0.5, y: rect.minY, width: 1, height: rect.height)
        } else if rect.height == 0 && rect.width > 0 {
            rect = CGRect(x: rect.minX, y: rect.minY - 0.5, width: rect.width, height: 1)
        }
        if let clipped {
            rect = rect.intersection(clipped)
        }
        guard !rect.isNull, rect.width > 0, rect.height > 0,
              rect.minX.isFinite, rect.minY.isFinite, rect.maxX.isFinite, rect.maxY.isFinite else {
            return nil
        }
        if let host = root.superlayer {
            return host.convert(rect, from: root)
        }
        return rect.offsetBy(dx: root.position.x, dy: root.position.y)
    }

    private func itemExtentInRoot(from layer: CALayer) -> CGRect {
        if layer.isHidden { return .null }
        let oid = ObjectIdentifier(layer)
        let mine = node[oid]
        if let mine, let content = filterShapes[mine.uid] ?? shadows[mine.uid]?.cast {
            return itemExtentInRoot(from: content)
        }
        if let shape = layer as? CAShapeLayer, let path = shape.path, !path.isEmpty {
            var transform = Self.affineTransform(from: shape, to: root)
            guard let mapped = path.copy(using: &transform) else { return .null }
            var box = mapped.boundingBoxOfPath
            if box.isNull { return .null }
            if shape.strokeColor != nil, shape.lineWidth > 0 {
                let sx = hypot(transform.a, transform.b)
                let sy = hypot(transform.c, transform.d)
                let half = shape.lineWidth * 0.5
                box = box.insetBy(dx: -half * max(sx, 1), dy: -half * max(sy, 1))
            }
            return box
        }
        if let run = textRuns[oid], !run.cells.isEmpty {
            return run.cells.applying(Self.affineTransform(from: layer, to: root))
        }
        var rect = CGRect.null
        let pic = mine.flatMap { pictures[$0.uid]?.layer }
        for sub in layer.sublayers ?? [] where sub !== layer.mask && sub !== pic {
            let child = itemExtentInRoot(from: sub)
            if !child.isNull {
                rect = rect.isNull ? child : rect.union(child)
            }
        }
        if layer.masksToBounds, !rect.isNull {
            let clipBox = layer.bounds.applying(Self.affineTransform(from: layer, to: root))
            rect = rect.intersection(clipBox)
        }
        return rect
    }

    /// Show or hide the shape-following focus ring overlay for `nodeId`.
    func setFocusRing(node nodeId: UInt32?, dark: Bool, accent: CGColor?) {
        focusOverlay.target = nodeId
        focusOverlay.dark = dark
        focusOverlay.accent = accent
        refreshFocusRing()
    }

    /// Recompute the focus ring path after a scene update or appearance change.
    func refreshFocusRing() {
        guard let target = focusOverlay.target,
              let host = root.superlayer,
              let path = itemFocusPath(for: target) else {
            focusOverlay.hide(clearTarget: false)
            return
        }
        focusOverlay.update(path: path, host: host, root: root, clipped: clipped != nil)
    }

    func placeFocusOverlay(in box: CGRect) {
        guard focusOverlay.container.superlayer != nil else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        focusOverlay.container.bounds = CGRect(origin: .zero, size: box.size)
        focusOverlay.container.position = box.origin
        CATransaction.commit()
    }

    func clearFocusOverlay(keepTarget: Bool) {
        focusOverlay.hide(clearTarget: !keepTarget)
    }
}
