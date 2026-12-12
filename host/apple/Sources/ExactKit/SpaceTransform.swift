// CSS's 3D transforms on both Apple platforms (LLP 1077 D8): `rotate` about
// an axis, `translate`'s z, a parent's `perspective` about its
// `perspective-origin`, and `backface-visibility`. Core Animation's layer
// transform is CSS's matrix (WebKit draws CSS 3D with it); its sublayers
// flatten into its plane, which is CSS's initial `transform-style: flat`.
import QuartzCore
#if os(iOS) || os(tvOS)
import UIKit
#else
import AppKit
#endif

extension NodeView {
    static let zeroAxis: [Double] = [0, 0, 0]

    /// A homography applied to a point (row major, projective).
    static func map(_ h: [Double], _ p: CGPoint) -> CGPoint {
        let w = h[6] * p.x + h[7] * p.y + h[8]
        guard abs(w) > 1e-9 else { return CGPoint(x: CGFloat.infinity, y: CGFloat.infinity) }
        return CGPoint(x: (h[0] * p.x + h[1] * p.y + h[2]) / w, y: (h[3] * p.x + h[4] * p.y + h[5]) / w)
    }

    /// The inverse of a 3×3 (row major), or nil when singular.
    /// Uses a scale-relative threshold so cancelling extreme scales stay
    /// invertible while truly singular or edge-on matrices remain rejected.
    static func invert(_ h: [Double]) -> [Double]? {
        let (a, b, c, d, e, f, g, hh, i) = (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7], h[8])
        let det = a * (e * i - f * hh) - b * (d * i - f * g) + c * (d * hh - e * g)
        let leibniz = abs(a * e * i) + abs(a * f * hh) + abs(b * d * i) + abs(b * f * g) + abs(c * d * hh) + abs(c * e * g)
        let lin = max(abs(a), abs(b), abs(d), abs(e))
        guard det.isFinite, leibniz.isFinite, abs(det) > 0, abs(det) > 1e-12 * leibniz else { return nil }
        if lin > 0, abs(i) > 0, abs(det) / lin / abs(i) <= 1e-12 * lin { return nil }
        let inv = [e * i - f * hh, c * hh - b * i, b * f - c * e,
                   f * g - d * i, a * i - c * g, c * d - a * f,
                   d * hh - e * g, b * g - a * hh, a * e - b * d].map { $0 / det }
        return inv.allSatisfy(\.isFinite) ? inv : nil
    }

    /// Determinant of a 4×4 `CATransform3D` in `Double` precision.
    private static func det4(_ m: CATransform3D) -> Double {
        let s0 = Double(m.m11) * Double(m.m22) - Double(m.m12) * Double(m.m21)
        let s1 = Double(m.m11) * Double(m.m23) - Double(m.m13) * Double(m.m21)
        let s2 = Double(m.m11) * Double(m.m24) - Double(m.m14) * Double(m.m21)
        let s3 = Double(m.m12) * Double(m.m23) - Double(m.m13) * Double(m.m22)
        let s4 = Double(m.m12) * Double(m.m24) - Double(m.m14) * Double(m.m22)
        let s5 = Double(m.m13) * Double(m.m24) - Double(m.m14) * Double(m.m23)
        let c5 = Double(m.m33) * Double(m.m44) - Double(m.m34) * Double(m.m43)
        let c4 = Double(m.m32) * Double(m.m44) - Double(m.m34) * Double(m.m42)
        let c3 = Double(m.m32) * Double(m.m43) - Double(m.m33) * Double(m.m42)
        let c2 = Double(m.m31) * Double(m.m44) - Double(m.m34) * Double(m.m41)
        let c1 = Double(m.m31) * Double(m.m43) - Double(m.m33) * Double(m.m41)
        let c0 = Double(m.m31) * Double(m.m42) - Double(m.m32) * Double(m.m41)
        return s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0
    }

    @inline(__always)
    var isZeroRotationAxis: Bool {
        rotationAxis.count == 3 && rotationAxis[0] == 0 && rotationAxis[1] == 0 && rotationAxis[2] == 0
    }

    /// The node's transform in space when it has one — a rotation out of the
    /// screen's plane or a z translation — about `origin` (from the layer's
    /// anchor), the `transform` list's matrix `list` after its scale, else
    /// nil and the 2D path applies. `shift` is what a lifted Arrange row
    /// already moved by its frame (macOS).
    func spaceTransform(origin d: CGPoint, scale s: CGPoint, list: CGAffineTransform, shift: CGPoint = .zero) -> CATransform3D? {
        let ax: CGFloat, ay: CGFloat, az: CGFloat
        if isZeroRotationAxis {
            if let nums = style["rotate_axis"]?.numbers {
                guard nums.count == 3 else { return nil }
                ax = nums[0]; ay = nums[1]; az = nums[2]
            } else {
                ax = 0; ay = 0; az = 1
            }
        } else {
            guard rotationAxis.count == 3 else { return nil }
            ax = rotationAxis[0]; ay = rotationAxis[1]; az = rotationAxis[2]
        }
        let z = number("translate_z")
        guard ax != 0 || ay != 0 || z != 0 else { return nil }
        var t = CATransform3DMakeTranslation(translate.x - shift.x + d.x, translate.y - shift.y + d.y, z)
        t = CATransform3DRotate(t, rotate * .pi / 180, ax, ay, az)
        t = CATransform3DScale(t, s.x, s.y, 1)
        if !list.isIdentity { t = CATransform3DConcat(CATransform3DMakeAffineTransform(list), t) }
        return CATransform3DTranslate(t, -d.x, -d.y, 0)
    }

    /// Whether the box stands in space: turned out of the screen's plane or
    /// moved along z. Only such a box is drawn off its frame in a way the
    /// platform's own hit test cannot see.
    var standsInSpace: Bool {
        if isZeroRotationAxis {
            if let nums = style["rotate_axis"]?.numbers, nums.count == 3, (nums[0] != 0 || nums[1] != 0) {
                return true
            }
        } else if rotationAxis.count == 3, (rotationAxis[0] != 0 || rotationAxis[1] != 0) {
            return true
        }
        return number("translate_z") != 0
    }

    /// Where Core Animation draws the box, as a homography (row major, as
    /// `NodeView.map` takes it) from its bounds to its superview's
    /// coordinates: its layer's transform about its anchor point, then the
    /// holder's `sublayerTransform` (the parent's perspective) about the
    /// holder's anchor, each read from the layer as drawn. Nil where the
    /// platform's own geometry is already where the box is drawn: on iOS a
    /// box not in space (UIKit converts through a 2D transform); on macOS an
    /// untransformed box, and a child a canvas's surface places itself.
    /// The 4×4 Core Animation transform from this box's bounds to its
    /// superview's coordinates (including the holder's `sublayerTransform`),
    /// or nil where the platform's own geometry already matches what is drawn.
    private var planeTransform: CATransform3D? {
        #if os(iOS) || os(tvOS)
        let own: CALayer? = standsInSpace ? layer : nil
        #else
        // AppKit sees no layer transform at all: translate, rotate, scale, a
        // press, a layout transition's offset, and the 3D rows alike.
        let own = placement == nil && !placementHidden && !CATransform3DIsIdentity(layer?.transform ?? CATransform3DIdentity) ? layer : nil
        #endif
        // The superview's layer holds the perspective (`applyPerspective`);
        // AppKit attaches it as the superlayer only once the window draws,
        // and a superview with no layer (a root) holds none.
        guard let own, let sup = superview else { return nil }
        func anchor(_ l: CALayer) -> CATransform3D {
            let b = l.bounds
            return CATransform3DMakeTranslation(b.minX + b.width * l.anchorPoint.x, b.minY + b.height * l.anchorPoint.y, 0)
        }
        #if os(iOS) || os(tvOS)
        var m = CATransform3DConcat(CATransform3DInvert(anchor(own)), own.transform)
        let position = own.position
        #else
        // Where the anchor sits in the superview: on macOS from the frame,
        // AppKit's own geometry, since the layer's position is in its
        // superlayer's space, which is not the superview's until a layerless
        // superview's subtree is attached and flipped. When this view and its
        // superview have opposite vertical orientations, flip Y before the
        // layer transform and place the anchor from the opposite vertical edge.
        let flip = isFlipped != sup.isFlipped
        var m = CATransform3DInvert(anchor(own))
        if flip { m = CATransform3DConcat(m, CATransform3DMakeScale(1, -1, 1)) }
        m = CATransform3DConcat(m, own.transform)
        let py = flip ? frame.maxY - frame.height * own.anchorPoint.y : frame.minY + frame.height * own.anchorPoint.y
        let position = CGPoint(x: frame.minX + frame.width * own.anchorPoint.x, y: py)
        #endif
        m = CATransform3DConcat(m, CATransform3DMakeTranslation(position.x, position.y, 0))
        if let holder = superview?.layer, !CATransform3DIsIdentity(holder.sublayerTransform) {
            let a = anchor(holder)
            m = CATransform3DConcat(CATransform3DConcat(CATransform3DConcat(m, CATransform3DInvert(a)), holder.sublayerTransform), a)
        }
        return m
    }

    var plane: [Double]? {
        guard let m = planeTransform else { return nil }
        // A point (x, y, 0, 1) times the row-vector matrix, z dropped.
        return [m.m11, m.m21, m.m41, m.m12, m.m22, m.m42, m.m14, m.m24, m.m44].map { Double($0) }
    }

    /// A point in the superview's coordinates on the box in space, in the
    /// box's own: the ray under the point meets the box's plane. Nil when
    /// the box takes no hit there, as CSS has it: the plane is behind the
    /// viewer, or its back face is toward them and `backface-visibility`
    /// hides it (which hides its subtree with it).
    func unproject(_ p: CGPoint, plane h: [Double]) -> CGPoint? {
        hidesBack(h) ? nil : NodeView.onPlane(p, h)
    }

    /// Whether the box's back face is toward the viewer and
    /// `backface-visibility: hidden` hides it: it is not drawn, so neither
    /// it nor anything in it takes a hit. Determined from the 3D transform's
    /// inverse `(M⁻¹).m33 = det(h) / det4(M) < 0` (CSS Transforms 2 §2.1), so
    /// a 2D reflection (`det(h) < 0` and `det4(M) < 0`) keeps its front face.
    func hidesBack(_ h: [Double]? = nil) -> Bool {
        guard style["backface_visibility"]?.string == "hidden", let m = planeTransform else { return false }
        let h = h ?? [m.m11, m.m21, m.m41, m.m12, m.m22, m.m42, m.m14, m.m24, m.m44].map { Double($0) }
        let detH = h[0] * (h[4] * h[8] - h[5] * h[7]) - h[1] * (h[3] * h[8] - h[5] * h[6]) + h[2] * (h[3] * h[7] - h[4] * h[6])
        let detM = Self.det4(m)
        guard detH.isFinite, detM.isFinite, detM != 0 else { return false }
        return (detH < 0) != (detM < 0)
    }

    /// The point on the plane under `p`, or nil when that is behind the viewer.
    static func onPlane(_ p: CGPoint, _ h: [Double]) -> CGPoint? {
        guard let inv = NodeView.invert(h) else { return nil }
        let q = NodeView.map(inv, p)
        guard q.x.isFinite, q.y.isFinite, h[6] * q.x + h[7] * q.y + h[8] > 0 else { return nil }
        return q
    }

    /// The 3D rows (LLP 1077 D8) go on again when any of them changed.
    func applySpace(changedFrom old: NodeStyle) {
        if style.isEmpty && old.isEmpty { return }
        if style["rotate_axis"] != old["rotate_axis"]
            || style["translate_z"] != old["translate_z"]
            || style["perspective"] != old["perspective"]
            || style["perspective_origin"] != old["perspective_origin"]
            || style["backface_visibility"] != old["backface_visibility"] {
            applyTransform(); applyPerspective()
        }
    }

    /// `perspective` on the box that holds the children, about
    /// `perspective-origin`, and `backface-visibility` on the box itself.
    func applyPerspective() {
        #if os(iOS) || os(tvOS)
        let own: CALayer? = layer
        let holder: CALayer? = container.layer
        #else
        let own = layer
        let holder = container.layer
        #endif
        let hidden = style["backface_visibility"]?.string == "hidden"
        if own?.isDoubleSided == hidden { own?.isDoubleSided = !hidden }
        guard let holder else { return }
        let d = number("perspective")
        guard d > 0 else {
            // Its own children's holder, as the set below writes (never the
            // parent's, whose perspective is the parent's own).
            if !CATransform3DIsIdentity(holder.sublayerTransform) { holder.sublayerTransform = CATransform3DIdentity }
            return
        }
        // The vanishing point, from the holder's anchor.
        let axes = style["perspective_origin"]?.array ?? []
        func axis(_ i: Int, _ size: CGFloat) -> CGFloat {
            guard axes.count == 2 else { return size / 2 }
            if let points = axes[i].number { return points }
            if case .object(let o) = axes[i], let pct = o["pct"]?.number { return size * pct / 100 }
            return size / 2
        }
        let b = holder.bounds
        let anchor = CGPoint(x: b.minX + b.width * holder.anchorPoint.x, y: b.minY + b.height * holder.anchorPoint.y)
        let o = CGPoint(x: axis(0, bounds.width) - anchor.x, y: axis(1, bounds.height) - anchor.y)
        var p = CATransform3DIdentity
        // CSS Transforms 2 §4.1: used perspective distance is at least 1 px.
        p.m34 = -1 / max(1, d)
        let t = CATransform3DConcat(CATransform3DConcat(CATransform3DMakeTranslation(-o.x, -o.y, 0), p), CATransform3DMakeTranslation(o.x, o.y, 0))
        if !CATransform3DEqualToTransform(holder.sublayerTransform, t) { holder.sublayerTransform = t }
    }
}

#if os(macOS)
// AppKit's geometry knows nothing of a layer's transform: its hit test and
// its conversions place every box at its frame. A transformed box — moved,
// turned, scaled, or in space — is drawn elsewhere, so these carry a point
// through each such box's plane, as the web's hit test does (LLP 1077 D8;
// Linux maps through the same plane).
extension NodeView {
    /// A hit-test point (in the superview's coordinates, AppKit's
    /// convention) moved to where AppKit's flat geometry finds what is drawn
    /// under it, when this box is transformed; nil when it takes no hit there.
    func spaceHit(_ point: NSPoint) -> NSPoint? {
        guard let h = plane, let sup = superview else { return point }
        return unproject(point, plane: h).map { convert($0, to: sup) }
    }

    /// `p` in `top`'s coordinates (the window's when nil) in this node's:
    /// AppKit's conversion, through the plane of each transformed box on the way.
    func descend(_ p: NSPoint, from top: NSView? = nil) -> NSPoint {
        var turned: [NodeView] = []
        var v: NSView? = self
        while let n = v, n !== top {
            if let node = n as? NodeView {
                if node !== self, let g = node.glassGeometry, g.a <= 0 || g.d <= 0 { return NSPoint(x: -1e9, y: -1e9) }
                if node.plane != nil { turned.append(node) }
            }
            v = n.superview
        }
        var p = p, at = top
        for node in turned.reversed() {
            guard let sup = node.superview, let h = node.plane else { continue }
            // Behind the viewer, the point is on no part of the box.
            p = NodeView.onPlane(sup.convert(p, from: at), h) ?? NSPoint(x: -1e9, y: -1e9)
            at = node
        }
        let local = convert(p, from: at)
        if let g = viewGeometry {
            let det = g.a * g.d - g.b * g.c
            guard det != 0, det.isFinite else { return NSPoint(x: -1e9, y: -1e9) }
            return local.applying(g.inverted())
        }
        return local
    }

    /// What this box's own view geometry draws its bounds through, in its
    /// coordinates: a grouped glass's (`GlassGeometryMac.swift`) or a frame
    /// holder's (`FrameScaleMac.swift`). AppKit converts a point into the box
    /// without it.
    var viewGeometry: CGAffineTransform? { glassGeometry ?? frameGeometryTransform }

    /// `p` in this node's coordinates in `top`'s (the window's when nil):
    /// `descend` the other way. With `includeSelf == false`, skips this node's
    /// own geometry and layer plane and applies only intermediate ancestors up to `top`.
    /// A `top` in another window (a sheet's or a popover's, and the page's)
    /// takes the point through the screen, as `convertAcross` takes a rect.
    func ascend(_ p: NSPoint, to top: NSView?, includeSelf: Bool = true) -> NSPoint {
        var p = includeSelf ? (viewGeometry.map { p.applying($0) } ?? p) : p, v: NSView = self
        while v !== top, let sup = v.superview {
            p = (includeSelf || v !== self) ? ((v as? NodeView)?.plane.map { NodeView.map($0, p) } ?? v.convert(p, to: sup)) : v.convert(p, to: sup)
            v = sup
        }
        guard v !== top else { return p }
        guard let top else { return v.convert(p, to: nil) }
        guard let theirs = v.window, let mine = top.window, theirs !== mine else { return top.convert(p, from: v) }
        return top.convert(mine.convertPoint(fromScreen: theirs.convertPoint(toScreen: v.convert(p, to: nil))), from: nil)
    }

    /// Whether this box has a non-identity layer plane without allocating its
    /// homography matrix (`plane`).
    private var hasPlane: Bool {
        superview != nil && placement == nil && !placementHidden && !CATransform3DIsIdentity(layer?.transform ?? CATransform3DIdentity)
    }

    /// Whether this node or one above it is drawn off its frame.
    var drawnOffFrame: Bool {
        var v: NSView? = self
        while let n = v {
            if let node = n as? NodeView, node.hasPlane || node.viewGeometry.map({ $0 != .identity }) == true { return true }
            v = n.superview
        }
        return false
    }

    /// Whether `view` lives inside this node while this node or an ancestor is
    /// drawn off its AppKit frame (so window pointer coordinates need `local(_:)`).
    /// Excludes fields lent into a toolbar or alert outside this subtree.
    func usesSpacePointerMap(for view: NSView) -> Bool {
        (drawnOffFrame || placedAncestor != nil) && view.isDescendant(of: self)
    }

    /// Maps a drawn window point into AppKit's untransformed window geometry
    /// for `view` when `view` sits inside a transformed box.
    func flatWindowPoint(for windowPoint: NSPoint, in view: NSView) -> NSPoint {
        guard usesSpacePointerMap(for: view) else { return windowPoint }
        return convert(local(windowPoint), to: nil)
    }
}

extension NSView {
    /// Converts a window point through `owner`'s plane transform while `mapping`
    /// is active during AppKit mouse tracking.
    func spaceConverted(_ point: NSPoint, from view: NSView?, owner: NodeView?, mapping: Bool, fallback: (NSPoint, NSView?) -> NSPoint) -> NSPoint {
        if mapping, view == nil, let owner, owner.usesSpacePointerMap(for: self) {
            return fallback(owner.local(point), owner)
        }
        return fallback(point, view)
    }
}
#endif

#if os(iOS) || os(tvOS)
package typealias SpaceView = UIView
#else
package typealias SpaceView = NSView
#endif

extension NodeView {
    /// `p` in this node's coordinates where it is drawn in `top`'s (the
    /// window's when nil): through each transformed box (UIKit's conversion
    /// carries them; AppKit's does not, so `ascend`), and through the
    /// placement of a child a canvas's surface placed (LLP 1014 D5), the
    /// canvas then carried out the same way — `local` the other way.
    func drawnPoint(_ p: CGPoint, in top: SpaceView? = nil) -> CGPoint {
        func out(_ v: NodeView, _ p: CGPoint, _ top: SpaceView?) -> CGPoint {
            #if os(iOS) || os(tvOS)
            return v.convert(p, to: top)
            #else
            return v.ascend(p, to: top)
            #endif
        }
        guard let placed = placedAncestor, let h = placed.placement, let canvas = placed.superview?.canvasOverlayOwner,
              top.map({ $0 !== placed && !$0.isDescendant(of: placed) }) ?? true else {
            return out(self, p, top)
        }
        return canvas.drawnPoint(NodeView.map(h, out(self, p, placed)), in: top)
    }

    /// The bounds in `top`'s coordinates of `r` as drawn (`drawnPoint`).
    func drawnRect(_ r: CGRect, in top: SpaceView? = nil) -> CGRect {
        let corners = [CGPoint(x: r.minX, y: r.minY), CGPoint(x: r.maxX, y: r.minY), CGPoint(x: r.maxX, y: r.maxY), CGPoint(x: r.minX, y: r.maxY)]
            .map { drawnPoint($0, in: top) }
        let xs = corners.map { $0.x }, ys = corners.map { $0.y }
        return CGRect(x: xs.min()!, y: ys.min()!, width: xs.max()! - xs.min()!, height: ys.max()! - ys.min()!)
    }

    /// Whether `drawnPoint` must carry a point through this box itself: a
    /// canvas places it, or (on macOS, whose conversion ignores layers) its
    /// layer is transformed.
    private var carriesDrawnPoints: Bool {
        #if os(iOS) || os(tvOS)
        placement != nil || placementHidden
        #else
        placement != nil || placementHidden || hasPlane || viewGeometry.map { $0 != .identity } == true
        #endif
    }

    /// Whether this view's own geometry transforms points off `parentOrigin + frame.origin`.
    private var transformsLocally: Bool {
        #if os(iOS) || os(tvOS)
        return carriesDrawnPoints || !transform.isIdentity || standsInSpace || !CATransform3DIsIdentity(layer.transform)
        #else
        return carriesDrawnPoints
        #endif
    }

    /// What this root box adds to `document`'s scrollable size: its drawn
    /// border box, plus what overflows it when it neither clips nor scrolls.
    /// Hidden roots keep their frame; singular or empty projections add nothing.
    package func documentReach(in document: SpaceView) -> CGRect {
        guard !isHidden else { return placedFrame }
        #if canImport(UIKit)
        let scrolls = scrollView != nil
        #else
        let scrolls = scroll != nil
        #endif
        if !scrolls && (!overflowClips || clipsOneAxis) { return documentOverflow(in: document) }
        let laid = laidOutBox
        guard !hasSingularTransform, laid.width > 0 || laid.height > 0 else { return .null }
        let box = drawnRect(laid, in: document)
        return box.origin.x.isFinite && box.origin.y.isFinite && box.width.isFinite && box.height.isFinite
            && box.width > 0 && box.height > 0 ? box : .null
    }

    /// Layout supplies the untransformed overflow; the presenter adds boxes
    /// carried outside it by transforms, stopping at each clipping boundary
    /// and clipping polygons in each one-axis `clip` ancestor's local
    /// coordinates before projecting through its transform.
    package func documentOverflow(in document: SpaceView) -> CGRect {
        typealias LocalClip = (node: NodeView, horizontal: Bool, lo: CGFloat, hi: CGFloat)
        func clipAxis(_ poly: [CGPoint], horizontal: Bool, lo: CGFloat, hi: CGFloat) -> [CGPoint] {
            var poly = poly
            let coord: (CGPoint) -> CGFloat = horizontal ? { $0.x } : { $0.y }
            for (sign, bound): (CGFloat, CGFloat) in [(1, lo), (-1, hi)] {
                guard var p = poly.last else { break }
                var pIn = sign * coord(p) >= sign * bound, out: [CGPoint] = []
                for q in poly {
                    let cp = coord(p), cq = coord(q), qIn = sign * cq >= sign * bound
                    if pIn != qIn, cq != cp {
                        let t = min(1, max(0, (bound - cp) / (cq - cp)))
                        out.append(horizontal
                            ? CGPoint(x: bound, y: p.y + t * (q.y - p.y))
                            : CGPoint(x: p.x + t * (q.x - p.x), y: bound))
                    }
                    if qIn { out.append(q) }
                    p = q; pIn = qIn
                }
                poly = out
            }
            return poly
        }
        /// `rect` in `start`'s coordinates as drawn in the document, cut by
        /// each one-axis clip in its own coordinates on the way up.
        func projectClipped(_ rect: CGRect, from start: NodeView, through clips: [LocalClip]) -> CGRect? {
            var poly = [CGPoint(x: rect.minX, y: rect.minY), CGPoint(x: rect.maxX, y: rect.minY), CGPoint(x: rect.maxX, y: rect.maxY), CGPoint(x: rect.minX, y: rect.maxY)]
            var source = start
            for clip in clips.reversed() {
                if source !== clip.node {
                    poly = poly.map { source.drawnPoint($0, in: clip.node) }
                    guard poly.allSatisfy({ $0.x.isFinite && $0.y.isFinite }) else { return nil }
                }
                poly = clipAxis(poly, horizontal: clip.horizontal, lo: clip.lo, hi: clip.hi)
                source = clip.node
            }
            let drawn = poly.map { source.drawnPoint($0, in: document) }
            guard drawn.allSatisfy({ $0.x.isFinite && $0.y.isFinite }) else { return nil }
            let xs = drawn.map { $0.x }, ys = drawn.map { $0.y }
            guard let minX = xs.min(), let maxX = xs.max(), let minY = ys.min(), let maxY = ys.max() else { return nil }
            return CGRect(x: minX, y: minY, width: maxX - minX, height: maxY - minY)
        }
        // The origin is already on the pixel grid. Snap the far edges from
        // its layout origin too, so a right-aligned root ends at the viewport.
        let far = grid.map { place in
            let scale = CGFloat(place.origin.scale)
            #if os(iOS) || os(tvOS)
            let origin = contentGridOrigin
            #else
            let origin = place.origin
            #endif
            return CGPoint(x: PixelGrid.length(contentOrigin.x + content.width, from: origin, vertical: false, scale: scale),
                           y: PixelGrid.length(contentOrigin.y + content.height, from: origin, vertical: true, scale: scale))
        } ?? CGPoint(x: contentOrigin.x + content.width, y: contentOrigin.y + content.height)
        // Its border box and what it holds (`content`, edges before its origin
        // included), as its own transform draws them: a transformed box counts
        // where it is drawn, not where layout put it, as Chromium counts one.
        let rootLaid = laidOutBox
        var held = CGRect(x: rootLaid.minX + contentOrigin.x, y: rootLaid.minY + contentOrigin.y,
                          width: max(0, far.x - contentOrigin.x), height: max(0, far.y - contentOrigin.y))
        if clipsOneAxis, held.width > 0 || held.height > 0 {
            if style["overflow_x"]?.string == "clip" {
                held = CGRect(x: rootLaid.minX, y: held.minY, width: rootLaid.width, height: held.height)
            } else {
                held = CGRect(x: held.minX, y: rootLaid.minY, width: held.width, height: held.height)
            }
        }
        var rootBox = rootLaid.width > 0 || rootLaid.height > 0 ? rootLaid : .null
        if held.width > 0 || held.height > 0 { rootBox = rootBox.isNull ? held : rootBox.union(held) }
        var reach: CGRect = .null
        if !hasSingularTransform, !rootBox.isNull {
            let box = drawnRect(rootBox, in: document)
            if box.origin.x.isFinite, box.origin.y.isFinite, box.width.isFinite, box.height.isFinite,
               box.width > 0, box.height > 0 {
                reach = box
            }
        }
        // A canvas placement or a transform needs corner conversion; untransformed
        // direct children accumulate their document origin by frame offset without
        // walking the view hierarchy per node.
        #if os(iOS) || os(tvOS)
        let rootCarried = placedAncestor != nil || transformsLocally
        let matchFlip = true
        let rootOrigin: CGPoint? = !rootCarried && bounds.origin == .zero && laidOutOrigin == .zero ? translationOrigin(in: document) : nil
        #else
        let rootCarried = placedAncestor != nil || drawnOffFrame
        let matchFlip = document.isFlipped
        let rootOrigin: CGPoint? = !rootCarried && bounds.origin == .zero ? translationOrigin(in: document) : nil
        #endif
        var below: [(NodeView, Bool, [LocalClip], CGPoint?)] = [(self, rootCarried, [], rootOrigin)]
        while let (child, carried, clips, knownOrigin) = below.popLast() {
            guard child.style["display"]?.string != "none", child.props["semanticTag"] != "dialog",
                  child.props["popover"] == nil else { continue }
            guard !child.hasSingularTransform else { continue }
            let laid = child.laidOutBox
            if (laid.width > 0 && laid.height > 0)
                || (carried && (laid.width > 0 || laid.height > 0)) {
                let box: CGRect?
                if carried || !clips.isEmpty {
                    box = projectClipped(laid, from: child, through: clips)
                } else if let origin = knownOrigin, child.bounds.origin == .zero, laid.origin == .zero {
                    box = CGRect(origin: origin, size: laid.size)
                } else {
                    box = child.convert(laid, to: document)
                }
                if let box, box.origin.x.isFinite, box.origin.y.isFinite, box.width.isFinite, box.height.isFinite,
                   box.width > 0, box.height > 0 {
                    reach = reach.union(box)
                }
            }
            #if canImport(UIKit)
            let scrolls = child.scrollView != nil
            #else
            let scrolls = child.scroll != nil
            #endif
            guard !scrolls else { continue }
            #if os(macOS)
            guard child.mayHaveChildNodes else { continue }
            #endif
            let childClips: [LocalClip]
            if !child.overflowClips {
                childClips = clips
            } else if child.clipsOneAxis {
                let pad = child.overflowPaddingBox
                let horizontal = child.style["overflow_x"]?.string == "clip"
                let lo = horizontal ? pad.minX : pad.minY
                let hi = horizontal ? pad.maxX : pad.maxY
                guard lo.isFinite, hi.isFinite, hi > lo else { continue }
                childClips = clips + [(node: child, horizontal: horizontal, lo: lo, hi: hi)]
            } else {
                continue
            }
            #if canImport(UIKit)
            if let flat = presenter?.flats.documentOverflow(of: child, project: { projectClipped($0, from: child, through: childClips) }) {
                reach = reach.union(flat)
            }
            let fastOrigin: CGPoint? = (!carried && child.container === child && child.semanticTag != "tr" && laid.origin == .zero) ? knownOrigin : nil
            child.forEachChildNode { next in
                let nextCarried = carried || next.transformsLocally
                let nextOrigin: CGPoint?
                if !nextCarried, let base = fastOrigin, next.bounds.origin == .zero, Self.isTranslationStep(next, matchingFlip: matchFlip) {
                    nextOrigin = CGPoint(x: base.x + next.placedFrame.origin.x, y: base.y + next.placedFrame.origin.y)
                } else {
                    nextOrigin = nil
                }
                below.append((next, nextCarried, childClips, nextOrigin))
            }
            #else
            let fastOrigin: CGPoint? = (!carried && child.container === child && child.semanticTag != "tr" && laid.origin == .zero) ? knownOrigin : nil
            child.forEachChildNode { next in
                let nextCarried = carried || next.transformsLocally
                let nextOrigin: CGPoint?
                if !nextCarried, let base = fastOrigin, matchFlip {
                    let nb = next.bounds, nf = next.frame
                    if nb.origin == .zero, nb.size == nf.size,
                       next.frameRotation == 0, next.boundsRotation == 0,
                       next.layer.map({ CATransform3DIsIdentity($0.sublayerTransform) }) ?? true {
                        let origin = (!next.hasFrameOutset && next.presenter?.ownerTerms.isCoverDirty(next.id) != true)
                            ? nf.origin : next.placedFrame.origin
                        nextOrigin = CGPoint(x: base.x + origin.x, y: base.y + origin.y)
                    } else {
                        nextOrigin = nil
                    }
                } else {
                    nextOrigin = nil
                }
                below.append((next, nextCarried, childClips, nextOrigin))
            }
            #endif
        }
        return reach
    }

    /// Whether `view` maps coordinates into its superview purely by translating
    /// by `frame.origin` (unit scale, zero rotation, zero bounds origin, no
    /// layer or sublayer transform, and matching `isFlipped` on macOS).
    private static func isTranslationStep(_ view: PlatformView, matchingFlip: Bool) -> Bool {
        guard view.bounds.origin == .zero, view.bounds.size == view.frame.size else { return false }
        #if os(macOS)
        guard view.isFlipped == matchingFlip, view.frameRotation == 0, view.boundsRotation == 0 else { return false }
        if let layer = view.layer, !CATransform3DIsIdentity(layer.transform) || !CATransform3DIsIdentity(layer.sublayerTransform) { return false }
        #else
        guard view.transform == .identity,
              CATransform3DIsIdentity(view.layer.transform),
              CATransform3DIsIdentity(view.layer.sublayerTransform) else { return false }
        #endif
        return true
    }

    /// Exact origin of `self` in `document` when every view from `self` up to
    /// `document` is translation-only; nil if any ancestor scales, rotates,
    /// flips, offsets its bounds origin, or transforms its layers.
    private func translationOrigin(in document: PlatformView) -> CGPoint? {
        #if os(macOS)
        let matchFlip = document.isFlipped
        guard document.bounds.origin == .zero, document.bounds.size == document.frame.size,
              document.boundsRotation == 0 else { return nil }
        if let layer = document.layer, !CATransform3DIsIdentity(layer.sublayerTransform) { return nil }
        #else
        let matchFlip = true
        guard document.bounds.origin == .zero, CATransform3DIsIdentity(document.layer.sublayerTransform) else { return nil }
        #endif
        var x: CGFloat = 0, y: CGFloat = 0
        var cur: PlatformView = self
        while cur !== document {
            guard Self.isTranslationStep(cur, matchingFlip: matchFlip), let up = cur.superview else { return nil }
            x += cur.frame.origin.x
            y += cur.frame.origin.y
            cur = up
        }
        return CGPoint(x: x, y: y)
    }
}
