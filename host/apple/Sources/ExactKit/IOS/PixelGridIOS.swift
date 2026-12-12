// Boxes on the device's pixel grid, as a browser paints them. Layout's
// frames are fractional (LLP 1001 §6). Drawn where they fall, UIKit blends a
// text raster or an edge across two device pixels: text blurs, and a 0.5 pt
// line covers two rows. Each box is drawn between its absolute edges, each
// taken to the nearest layout unit of 1/64 point and then scaled and rounded
// half up to a device pixel, so edges that meet in layout meet when drawn
// and a box's size is the distance between its rounded edges, as a browser
// snaps a painted rectangle in its own pixels (Chromium's
// `ToPixelSnappedRect`, WebKit's `snapRectToDevicePixels`). Taking an edge
// to a layout unit first makes a half that floating point left a hair short
// a half, where the half lies on the layout grid; it is the absolute
// position that is taken there, once, so two boxes' edges that meet in
// layout are one value when rounded. For a box whose two edges round to the
// same pixel, `place` gives a drawn rectangle (`GridPlace.drawn`) with no
// size along that axis. Safari drew a filled `-exact-hairline` box at 475.5
// points on the iPhone Duo as nothing, as this host does; Chromium's
// `SnapSizeToPixel` instead keeps a positive length one layout pixel long
// where its rounded edges coincide and, quantized to layout units of 1/64
// layout pixel, it is more than four of them. The host keeps the zero, since
// a minimum would need matching changes where a box's drawn geometry is
// worked out apart from its frame: `length` snaps a scroller's content
// extent; `drawnContentBox()` snaps a box's content rectangle on its own,
// which a minimum could set a pixel past the box where its content collapses
// at the trailing edge; reach snaps an outset of the layout frame;
// layout-only hit regions snap their own rectangles; and an image flight
// fits its content from layout geometry and crops by a fraction of the
// flight's bounds. Each box keeps its absolute layout origin, fractional, in
// points, and its absolute drawn origin in whole device pixels, so the
// rounding is exact however deep the tree. A container UIKit places (a cell,
// the window) is an origin on the grid.
#if os(iOS) || os(tvOS)
import UIKit

/// An absolute origin: as layout placed it, in points, and drawn, in device
/// pixels of `scale`, so one drawn for another display is another origin.
package struct GridOrigin: Equatable {
    package var layoutX: CGFloat = 0, layoutY: CGFloat = 0
    package var pixelX = 0, pixelY = 0, scale = 0
    package static let zero = GridOrigin()
}

package struct GridPlace: Equatable {
    /// The frame layout sent, in the parent's coordinates.
    package var layout: CGRect
    /// The frame drawn, in the parent's drawn coordinates.
    package var drawn: CGRect
    /// The box's own absolute origin, which its children are placed from.
    package var origin: GridOrigin
    /// The parent's absolute origin this box was placed from.
    package var parentOrigin: GridOrigin = .zero
}

package enum PixelGrid {
    /// `v` points in layout units of 1/64 point, to the nearest.
    static func units(_ v: CGFloat) -> Int {
        let u = (v * 64).rounded()
        return u.isFinite ? Int(max(-1e15, min(1e15, u))) : 0
    }
    /// The device pixel `u` layout units round to, a half up.
    static func pixel(_ u: Int, scale: Int) -> Int {
        let n = 2 * u * scale + 64
        return n >= 0 ? n / 128 : -((-n + 127) / 128)
    }
    /// The device pixel an absolute position of `v` points rounds to.
    static func pixel(_ v: CGFloat, scale: Int) -> Int { pixel(units(v), scale: scale) }
    /// Device pixels a point, as a whole number (every iOS and tvOS display's is).
    static func scale(_ s: CGFloat) -> Int { max(1, Int(s.rounded())) }

    /// `rect`, laid out in a parent whose absolute origin is `parent`, with
    /// each edge on its nearest device pixel.
    package static func place(_ rect: CGRect, in parent: GridOrigin, scale s: CGFloat) -> GridPlace {
        let scale = scale(s), k = CGFloat(scale)
        let x = parent.layoutX + rect.minX, y = parent.layoutY + rect.minY
        let px = pixel(x, scale: scale), py = pixel(y, scale: scale)
        let px1 = pixel(x + rect.width, scale: scale), py1 = pixel(y + rect.height, scale: scale)
        let drawn = CGRect(x: CGFloat(px - parent.pixelX) / k, y: CGFloat(py - parent.pixelY) / k,
                           width: CGFloat(px1 - px) / k, height: CGFloat(py1 - py) / k)
        return GridPlace(layout: rect, drawn: drawn, origin: GridOrigin(layoutX: x, layoutY: y, pixelX: px, pixelY: py, scale: scale), parentOrigin: parent)
    }

    /// How far a box placed at `place` moves, drawn, for a layout
    /// displacement of `by` (a sticky box's): the difference of its rounded
    /// origins, so the moved box is on the grid too.
    package static func shift(_ place: GridPlace, by: CGPoint, scale s: CGFloat) -> CGPoint {
        let o = place.origin, scale = o.scale > 0 ? o.scale : scale(s), k = CGFloat(scale)
        return CGPoint(x: CGFloat(pixel(o.layoutX + by.x, scale: scale) - o.pixelX) / k,
                       y: CGFloat(pixel(o.layoutY + by.y, scale: scale) - o.pixelY) / k)
    }

    /// A content `length` from a box placed at `origin`, ending where its
    /// last edge is drawn: a scroller's extent, so its last pixel row is
    /// reachable.
    package static func length(_ length: CGFloat, from origin: GridOrigin, vertical: Bool, scale s: CGFloat) -> CGFloat {
        let scale = origin.scale > 0 ? origin.scale : scale(s) // the pixels `origin` counts
        let end = vertical ? pixel(origin.layoutY + length, scale: scale) - origin.pixelY : pixel(origin.layoutX + length, scale: scale) - origin.pixelX
        return CGFloat(end) / CGFloat(scale)
    }

    /// `v` on the nearest device pixel inside `low...high`, both ends taken
    /// onto the grid inward: a scroll offset UIKit will not clamp off it.
    package static func clamp(_ v: CGFloat, _ low: CGFloat, _ high: CGFloat, scale s: CGFloat) -> CGFloat {
        let k = CGFloat(scale(s))
        // Native inset sums can miss an integral pixel by a few ULP.
        func pixels(_ value: CGFloat) -> CGFloat {
            let value = value * k, nearest = value.rounded()
            return abs(value - nearest) <= max(1e-9, value.ulp * 8) ? nearest : value
        }
        let lo = pixels(low).rounded(.up) / k, hi = max(lo, pixels(high).rounded(.down) / k)
        return min(max(round(v, scale: s), lo), hi)
    }

    /// `v` points on the nearest device pixel, a half up.
    package static func round(_ v: CGFloat, scale s: CGFloat) -> CGFloat {
        let scale = scale(s)
        return CGFloat(pixel(v, scale: scale)) / CGFloat(scale)
    }

}

extension PixelGrid {
    /// Programmatic offsets use the scroller's display. Unclamped writes
    /// preserve a rubber band past the native range; in-range targets snap inward.
    package static func offset(_ point: CGPoint, in scroll: UIScrollView, clamped: Bool = true) -> CGPoint {
        let s = max(1, scroll.traitCollection.displayScale)
        let i = scroll.adjustedContentInset
        func snap(_ value: CGFloat, low: CGFloat, high: CGFloat) -> CGFloat {
            if !clamped, value < low || value > max(low, high) { return round(value, scale: s) }
            return clamp(value, low, high, scale: s)
        }
        return CGPoint(x: snap(point.x, low: -i.left, high: scroll.contentSize.width + i.right - scroll.bounds.width),
                       y: snap(point.y, low: -i.top, high: scroll.contentSize.height + i.bottom - scroll.bounds.height))
    }
    /// How far, in device pixels, an offset UIKit hands back may sit from the
    /// value it was given and still be that value: it returns one a ULP or so
    /// off (5/3 at scale 3 came back 1.6666666666666665). An exact compare
    /// took that for the port moving: a smooth correction restarted every
    /// frame and never advanced (SmoothCollectionIOSTests). A real move (a
    /// clamp, a drag, a reader's scroll) is a pixel or more.
    package static let readBackSlop: CGFloat = 0.01
    /// `a` and `b` the same offset of `scroll`'s, within `readBackSlop` of its pixels.
    package static func same(_ a: CGFloat, _ b: CGFloat, in scroll: UIScrollView) -> Bool {
        abs(a - b) <= readBackSlop / max(1, scroll.traitCollection.displayScale)
    }
    package static func same(_ a: CGPoint, _ b: CGPoint, in scroll: UIScrollView) -> Bool {
        same(a.x, b.x, in: scroll) && same(a.y, b.y, in: scroll)
    }
}

extension NodeView {
    /// The absolute origin children in `container` are placed from. A scroll view's
    /// content scrolls in its own pixel-snapped coordinate space (`PixelGrid.offset`),
    /// independent of where the scroller's laid-out box sits under moving bars.
    package var contentGridOrigin: GridOrigin {
        scrollView != nil ? GridOrigin(scale: grid?.origin.scale ?? 0) : (grid?.origin ?? .zero)
    }
}

extension Presenter {
    /// Device pixels a point, of the display the page is drawn on. Before
    /// the page has one, whole points, which are on every display's grid.
    package var gridScale: CGFloat { max(1, root.traitCollection.displayScale) }
    /// The scale to place a box under `parent` at: the parent's own, so a
    /// flying subtree the display-scale pass left stays on one grid until it
    /// lands; else the display's.
    package func gridScale(under parent: GridOrigin) -> CGFloat { parent.scale > 0 ? CGFloat(parent.scale) : gridScale }

    /// The absolute origin `view` is placed from: that of the node whose
    /// children it is among (for a row a grouped list carried into its cell,
    /// the node it was carried from), else a container on the grid (a cell,
    /// the window).
    package func gridOrigin(above view: UIView) -> GridOrigin {
        func origin(_ holder: UIView) -> GridOrigin? {
            var ancestor: UIView? = holder
            while let a = ancestor, !(a is NodeView) { ancestor = a.superview }
            guard let node = ancestor as? NodeView, node.container === holder || node.scrollportHolder === holder else { return nil }
            return holder === node.scrollportHolder ? (node.grid?.origin ?? .zero) : node.contentGridOrigin
        }
        guard let holder = view.superview else { return .zero }
        if let fixed = fixedOverlay.gridOrigin(above: holder) { return fixed }
        // A node lifted over the tab container is placed from its parent's origin (LLP 1083.000 D4)
        if let parent = navigation.lifted?.parent(of: view) { return parent.grid?.origin ?? .zero }
        if let found = origin(holder) { return found }
        guard groupedLists?.carriesRows == true, let home = groupedLists?.logicalParent(of: view) else { return .zero }
        return origin(home) ?? .zero
    }

    /// A frame layout sent for `v`, drawn on the grid; a box whose origin
    /// moves moves its children's edges with it. Inside an animation UIKit
    /// has open, it moves only if the last frame showed it (`moveOrPlace`).
    package func applyFrame(_ v: NodeView, _ rect: CGRect) { moveOrPlace(v) { frame(v, rect) } }
    private func frame(_ v: NodeView, _ rect: CGRect) {
        let origin = gridOrigin(above: v)
        let place = PixelGrid.place(rect, in: origin, scale: gridScale(under: origin))
        let moved = place.origin != v.grid?.origin
        v.grid = place
        // Defer frame updates for views holding outsets or managed scroller terms so reach and cover settle once in `owners.writeScrollers()` (LLP 1123 D13)
        let deferCover = applying && v.field == nil && v.textArea == nil && v.surface == nil && v.kind != "native"
            && (v.hasFrameOutset || (v.scrollView != nil && v.extras?.scrollTerms != nil))
        var reached: (frame: CGRect, origin: CGPoint)?
        if deferCover {
            owners.noteCoverDirty(v.id)
        } else {
            // A frame is set untransformed (UIKit's `frame` is undefined
            // under a transform); the presentation goes back on after.
            if v.transform != .identity { v.transform = .identity }
            // A box is drawn past its frame by its reach and ancestor cover (LLP 1123 D13)
            reached = v.reached(place)
            let framed = reached?.frame ?? v.unreachedFrameInParent(at: place)
            let frameChanged = v.frame != framed
            if v.kind == "native", framed.size != v.frame.size, Presenter.animationMayBeOpen, let natives = session?.natives {
                natives.resize(v) { v.frame = framed }
            } else if frameChanged {
                v.frame = framed
            }
            if v.bounds.origin != .zero { v.bounds.origin = .zero }
            let nextOrigin = reached?.origin ?? .zero
            let originChanged = v.laidOutOrigin != nextOrigin
            if originChanged, nextOrigin != .zero || v.extras != nil { v.more.laidOutOrigin = nextOrigin }
            let nextParentOrigin = v.parentLaidOutOrigin
            if nextParentOrigin != v.appliedParentOrigin, nextParentOrigin != .zero || v.extras != nil {
                v.more.appliedParentOrigin = nextParentOrigin
            }
            if originChanged { v.repositionChildrenForOriginChange() }
            if frameChanged || originChanged, v === navigation.container { navigation.fitOwner() }
            if let parent = v.parentNode, v.hasFrameOutset || parent.cover != .zero {
                if applying { owners.noteCoverDirty(parent.id) } else { v.syncAncestorsCover() }
            }
        }
        if v.kind == "image" {
            v.hasPresenterFrame = true
            if v.hasLayoutBox, v.laidOutBox.width <= 0 || v.laidOutBox.height <= 0, v.flightLook == nil { session?.rasters?.resized(v) }
        }
        if v.isParagraph { v.textRasterGeometryChanged() }
        // A scroller the kernel gives terms is placed with its reach as the batch writes it (`OwnerBlocks.write`), so a
        // box and a reach that move in one batch place its scroll view once. A native scroll view (a grouped list's) is
        // placed by its list once the batch's ops stand (`GroupedListView.mount`), and at once outside a batch.
        let native = applying ? nil : v.scrollView
        if applying, v.extras?.scrollTerms != nil, v.scrollView != nil { owners.write(v.id) }
        else if let sv = v.scroll ?? native { v.placeScrollFrame(sv, v.scrollFrame) }
        v.scrollPortChanged()
        if v.fieldWaits, rect.width > 0 || rect.height > 0 { v.makeWaitingField() } // its box laid out (MenuHost.waitingFields)
        if v.field != nil { v.layoutField() }
        if v.textArea != nil { v.layoutTextArea() }
        if !deferCover {
            if let m = v.metal, m.frame != v.laidOutBox { m.frame = v.laidOutBox }
            if let o = v.overlay, o.frame != v.laidOutBox { o.frame = v.laidOutBox }
            if v.scrollportHolder != nil { ScrollportBars.raise(in: v) }
            if v.boxExtension != nil { v.placeExtension() }
            if let w = v.web, w.frame != v.ownBox { w.frame = v.ownBox }
            if v.reach != .zero || reached != nil { v.fitArrangement() }
            v.applyTransform()
            menus.framed(v)
            fixedOverlay.raise(in: v)
            stickies.regridded(v.id)
        }
        if v.scroll != nil { if applying { scrollFitOwed.insert(v.id) } else { v.fitScroll() } }
        if v.surface != nil { v.applySurface() } // its size is the laid-out one plus `layoutResize`
        if moved, v.hasChildNodes || v.scrollportHolder != nil || flats.hasChildren(of: v.id) {
            if applying { gridMoved.append(v) } else { regridChildren(of: v) }
        }
    }

    /// `parent`'s children drawn again from its origin: those whose drawn
    /// frame changes, and theirs in turn.
    func regridChildren(of parent: NodeView) {
        let parentOrigin = parent.grid?.origin ?? .zero
        let scale = gridScale(under: parentOrigin)
        let targetScale = PixelGrid.scale(scale)
        let contentOrigin = parent.scrollView != nil ? GridOrigin(scale: targetScale) : parentOrigin
        func regrid(_ child: NodeView, in origin: GridOrigin) {
            guard let old = child.grid else { return }
            if old.parentOrigin == origin && old.origin.scale == targetScale { return }
            let place = PixelGrid.place(old.layout, in: origin, scale: scale)
            guard place != old else { return }
            // Drawn where it was in its parent, which moved by whole pixels (a row below one inserted above it):
            // only the absolute origin its own children are placed from changes, and its box keeps its frame.
            if place.drawn == old.drawn {
                child.grid = place
                if child.isParagraph && child.textRaster != nil {
                    moveOrPlace(child) { child.placeTextRaster() } // its text's box is placed from its absolute origin
                }
                if child.extras?.scrollTerms != nil, child.scrollView != nil { owners.write(child.id) }
                menus.framed(child); stickies.regridded(child.id)
                regridChildren(of: child)
                return
            }
            applyFrame(child, old.layout)
        }
        for case let child as NodeView in parent.container.subviews { regrid(child, in: contentOrigin) }
        parent.scrollportHolder?.bars.compactMap(\.view).forEach { regrid($0, in: parentOrigin) } // a scroller's bars on its scrollport
        navigation.lifted?.lifted(from: parent).forEach { regrid($0, in: parentOrigin) }
        // A grouped list's carried rows are its children too, in their cells.
        if groupedLists?.carriesRows == true { groupedLists?.carried(from: parent.container).forEach { regrid($0, in: contentOrigin) } }
        flats.regrid(parent: parent)
    }

    /// The children of the boxes a batch moved, drawn again before its flat
    /// leaves are flushed, shallowest first: a child's own frame op may have
    /// placed it before its parent's, and each box is then placed from its
    /// parent's final origin once, not once for each ancestor that moved.
    func regridMoved() {
        guard !gridMoved.isEmpty else { flightHost.regridSlots(); return }
        var depthMemo: [ObjectIdentifier: Int] = [:]
        func depth(_ v: UIView) -> Int {
            let key = ObjectIdentifier(v)
            if let cached = depthMemo[key] { return cached }
            let d = layoutParent(of: v).map { 1 + depth($0) } ?? 0
            depthMemo[key] = d
            return d
        }
        let run = {
            while !self.gridMoved.isEmpty {
                var seen = Set<ObjectIdentifier>()
                var round: [(NodeView, Int)] = []
                round.reserveCapacity(self.gridMoved.count)
                for v in self.gridMoved where v.grid != nil && seen.insert(ObjectIdentifier(v)).inserted {
                    round.append((v, depth(v)))
                }
                if round.count > 1 { round.sort { $0.1 < $1.1 } }
                self.gridMoved.removeAll(keepingCapacity: true)
                for (v, _) in round where v.grid != nil { self.regridChildren(of: v) }
            }
            self.flightHost.regridSlots()
        }
        if !Presenter.animationMayBeOpen { Presenter.withoutAnimation(run) } else { run() }
    }


    /// Every box drawn again on a new display's grid, parents first, each
    /// from its authored parent (carried rows go home for it, as before a
    /// batch, and are carried into their cells again before it returns); a
    /// flying view is left to its flight, which lands it. Then the flat
    /// leaves, and each scroller's end and offset.
    func regridAll() {
        groupedLists?.prepare()
        func depth(_ v: UIView) -> Int { var d = 0, s = layoutParent(of: v); while let x = s { d += 1; s = layoutParent(of: x) }; return d }
        // A flying view's subtree is placed from it, which its landing places.
        func flying(_ v: UIView) -> Bool {
            var at: UIView? = v
            while let a = at { if let n = a as? NodeView, flightHost.isFlying(n) { return true }; at = layoutParent(of: a) }
            return false
        }
        for (v, _) in views.values.map({ ($0, depth($0)) }).sorted(by: { $0.1 < $1.1 }) where !flying(v) {
            if let layout = v.grid?.layout { applyFrame(v, layout) }
        }
        flats.regridAll { !flying($0) }
        flightHost.regridSlots()
        let s = gridScale
        for id in scrollers {
            guard let v = views[id], let sv = v.scrollView, !flying(v) else { continue }
            v.fitScroll()
            guard !sv.scrollsItself else { continue }
            let i = sv.adjustedContentInset
            let offset = CGPoint(x: PixelGrid.clamp(sv.contentOffset.x, -i.left, sv.contentSize.width + i.right - sv.bounds.width, scale: s),
                                 y: PixelGrid.clamp(sv.contentOffset.y, -i.top, sv.contentSize.height + i.bottom - sv.bounds.height, scale: s))
            if !PixelGrid.same(sv.contentOffset, offset, in: sv) { ScrollView.writingOffset { sv.contentOffset = offset } }
        }
        flats.flush()
        // Carry the rows into their cells again in the same work, as a
        // batch does as it ends: a frame drawn before the projection's turn
        // would show the cells without them. Inside a batch, its own sync
        // carries them.
        if !applying { groupedLists?.sync(changed: []) }
        requestProjectionSync()
    }

    /// `view`, newly among its parent's children (or the roots), drawn from there.
    package func regrid(_ view: NodeView) {
        let origin = gridOrigin(above: view)
        guard let old = view.grid else { return }
        let placed = PixelGrid.place(old.layout, in: origin, scale: gridScale(under: origin))
        if placed != old || view.parentLaidOutOrigin != view.appliedParentOrigin { applyFrame(view, old.layout) }
    }
}
#endif
