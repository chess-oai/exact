// Boxes on the device's pixel grid on the Mac, as `IOS/PixelGridIOS.swift`
// draws them on iOS and as a browser paints them. Layout's frames are
// fractional (LLP 1001 §6). Drawn where they fall, a view's layer sits a
// fraction of a device pixel off the grid and Core Animation blends it, its
// edges and its text, across two device rows. Each box is drawn between its
// absolute edges, each taken to the nearest layout unit of 1/64 point (a CSS
// px) and then scaled and rounded half up to a device pixel, so edges that
// meet in layout meet when drawn, as a browser snaps a painted rectangle in
// its own pixels (Chromium's `ToPixelSnappedRect`, WebKit's
// `snapRectToDevicePixels`). For a box whose two edges round to the same
// pixel, `place` gives a drawn rectangle (`GridPlace.drawn`) with no size
// along that axis, as on iOS, where the header of `IOS/PixelGridIOS.swift`
// says why. Each box keeps its absolute layout origin, fractional, in
// points, and its absolute drawn origin in whole device pixels, so the
// rounding is exact however deep the tree. The device pixels per layout
// point are the backing scale times the page zoom (`ZoomMac.swift`: 2.5 at
// 125% on a 2x display), so the scale here is not always whole, as iOS's is.
// A container AppKit places (the page, a dialog's or a popover's place, a
// table's cell) is an origin on the grid.
#if os(macOS)
import AppKit

/// An absolute origin: as layout placed it, in points of the page (CSS px),
/// and drawn, in device pixels of `scale`, so one drawn at another scale is
/// another origin.
package struct GridOrigin: Equatable {
    package var layoutX: CGFloat = 0, layoutY: CGFloat = 0
    package var pixelX = 0, pixelY = 0
    /// Device pixels a point; 0 before any.
    package var scale: CGFloat = 0
    package static let zero = GridOrigin()
}

package struct GridPlace: Equatable {
    /// The frame layout sent, in the parent's coordinates.
    package var layout: CGRect
    /// The frame drawn, in the parent's drawn coordinates.
    package var drawn: CGRect
    /// The box's own absolute origin, which its children are placed from.
    package var origin: GridOrigin

    var baselineDrop: CGFloat { origin.scale > 0 ? origin.layoutY - CGFloat(origin.pixelY) / origin.scale : 0 }
}

package enum PixelGrid {
    /// `v` points in layout units of 1/64 point, to the nearest.
    static func units(_ v: CGFloat) -> Int {
        let u = (v * 64).rounded()
        return u.isFinite ? Int(max(-1e15, min(1e15, u))) : 0
    }
    /// The device pixel `u` layout units round to, a half up. Exact at a
    /// whole scale: `u × scale / 64` is then a binary fraction.
    static func pixel(_ u: Int, scale: CGFloat) -> Int {
        let p = (CGFloat(u) * scale / 64 + 0.5).rounded(.down)
        return p.isFinite ? Int(max(-1e15, min(1e15, p))) : 0
    }
    /// The device pixel an absolute position of `v` points rounds to.
    static func pixel(_ v: CGFloat, scale: CGFloat) -> Int { pixel(units(v), scale: scale) }
    /// Device pixels a point; whole points for none.
    static func scale(_ s: CGFloat) -> CGFloat { s.isFinite && s > 0 ? s : 1 }

    /// `rect`, laid out in a parent whose absolute origin is `parent`, with
    /// each edge on its nearest device pixel.
    package static func place(_ rect: CGRect, in parent: GridOrigin, scale s: CGFloat) -> GridPlace {
        let k = scale(s)
        let x = parent.layoutX + rect.minX, y = parent.layoutY + rect.minY
        let px = pixel(x, scale: k), py = pixel(y, scale: k)
        let px1 = pixel(x + rect.width, scale: k), py1 = pixel(y + rect.height, scale: k)
        let drawn = CGRect(x: CGFloat(px - parent.pixelX) / k, y: CGFloat(py - parent.pixelY) / k,
                           width: CGFloat(px1 - px) / k, height: CGFloat(py1 - py) / k)
        return GridPlace(layout: rect, drawn: drawn, origin: GridOrigin(layoutX: x, layoutY: y, pixelX: px, pixelY: py, scale: k))
    }

    /// How far a box placed at `place` moves, drawn, for a layout
    /// displacement of `by` (a sticky box's): the difference of its rounded
    /// origins, so the moved box is on the grid too.
    package static func shift(_ place: GridPlace, by: CGPoint, scale s: CGFloat) -> CGPoint {
        let o = place.origin, k = o.scale > 0 ? o.scale : scale(s)
        return CGPoint(x: CGFloat(pixel(o.layoutX + by.x, scale: k) - o.pixelX) / k,
                       y: CGFloat(pixel(o.layoutY + by.y, scale: k) - o.pixelY) / k)
    }

    /// A content `length` from a box placed at `origin`, ending where its
    /// last edge is drawn: a scroller's extent, so its last pixel row is
    /// reachable.
    package static func length(_ length: CGFloat, from origin: GridOrigin, vertical: Bool, scale s: CGFloat) -> CGFloat {
        let k = origin.scale > 0 ? origin.scale : scale(s) // the pixels `origin` counts
        let end = vertical ? pixel(origin.layoutY + length, scale: k) - origin.pixelY : pixel(origin.layoutX + length, scale: k) - origin.pixelX
        return CGFloat(end) / k
    }

    /// `v` points on the nearest device pixel, a half up.
    package static func round(_ v: CGFloat, scale s: CGFloat) -> CGFloat {
        let k = scale(s)
        return CGFloat(pixel(v, scale: k)) / k
    }
}

extension NodeView {
    /// The absolute origin children in `container` are placed from. A scroll view's
    /// content scrolls in its own coordinate space, independent of where the scroller's
    /// laid-out box sits under moving bars or split dividers.
    package var contentGridOrigin: GridOrigin {
        scroll != nil ? GridOrigin(scale: grid?.origin.scale ?? 0) : (grid?.origin ?? .zero)
    }
}

extension Presenter {
    /// Device pixels a point of the page: the window's backing scale times
    /// the page zoom (`ExactSession.devicePixelScale`, which text line boxes
    /// round to too). Without a session, the page view's own.
    package var gridScale: CGFloat { session?.devicePixelScale ?? root.pixelScale ?? 1 }
    /// The scale to place a box under `parent` at: the parent's own, so a
    /// subtree stays on one grid until the scale pass reaches it; else the page's.
    package func gridScale(under parent: GridOrigin) -> CGFloat { parent.scale > 0 ? parent.scale : gridScale }

    /// The absolute origin `view` is placed from: that of the node whose
    /// children it is among, else a container on the grid.
    package func gridOrigin(above view: NSView) -> GridOrigin {
        guard let holder = view.superview else { return .zero }
        if let fixed = fixedOverlay.gridOrigin(above: holder) { return fixed }
        var ancestor: NSView? = holder
        while let a = ancestor, !(a is NodeView) { ancestor = a.superview }
        guard let node = ancestor as? NodeView,
              node.container === holder || holder === ScrollportBars.holders.object(forKey: node) else { return .zero }
        return holder === ScrollportBars.holders.object(forKey: node) ? (node.grid?.origin ?? .zero) : node.contentGridOrigin
    }

    /// Where `v` is drawn for a layout frame `rect`. A box a host places
    /// itself (a dialog in the top layer, a popover, a table's row in its
    /// cell) is an origin of its own, its children placed from its corner.
    func gridPlace(_ v: NodeView, _ rect: CGRect) -> GridPlace {
        if hostPlaces(v) { return GridPlace(layout: rect, drawn: rect, origin: GridOrigin(scale: PixelGrid.scale(v.superview?.pixelScale ?? gridScale))) }
        // A flying box is placed from its slot, where it lands.
        let at: NSView = flightHost.slot(of: v) ?? v
        let origin = gridOrigin(above: at)
        return PixelGrid.place(rect, in: origin, scale: gridScale(under: origin))
    }
    private func hostPlaces(_ v: NodeView) -> Bool {
        dialogs.owns(v) || menus.owns(v) || v.superview is TableRowCell || v.superview is DataTableCell
    }

    /// Whether `next` shifts `previous` by an exact whole number of device pixels
    /// at the same scale, leaving every descendant's subpixel phase and drawn frame
    /// invariant.
    private static func wholePixelShift(from previous: GridOrigin, to next: GridOrigin) -> Bool {
        let scale = next.scale
        guard scale > 0, previous.scale == scale else { return false }
        let dux = PixelGrid.units(next.layoutX) - PixelGrid.units(previous.layoutX)
        let duy = PixelGrid.units(next.layoutY) - PixelGrid.units(previous.layoutY)
        return abs(CGFloat(dux) * scale - CGFloat(next.pixelX - previous.pixelX) * 64) < 1e-6
            && abs(CGFloat(duy) * scale - CGFloat(next.pixelY - previous.pixelY) * 64) < 1e-6
    }

    /// Advance descendant `grid.origin` in place after an exact whole-pixel
    /// shift of `parent`, avoiding `PixelGrid.place` and `subviews` bridging
    /// across plain row subtrees. Returns `false` if any descendant needs the
    /// full `regridChildren` pass (falling back is idempotent because each
    /// child's `grid.layout` is unchanged).
    private func shiftWholePixel(of parent: NodeView, dx: CGFloat, dy: CGFloat, dpx: Int, dpy: Int, scale: CGFloat) -> Bool {
        guard parent.scroll == nil,
              ScrollportBars.holders.object(forKey: parent) == nil,
              fixedOverlay.gridOrigin(above: parent.container) == nil else { return false }
        let ids = chrome.childIDs(of: parent.id)
        for id in ids {
            guard let child = views[id], child.nodeSuperview === parent else { continue }
            guard var old = child.grid else { return false }
            guard old.origin.scale == scale, !child.hasFrameOutset, child.arrangeShift == .zero,
                  !hostPlaces(child), flightHost.slot(of: child) == nil else { return false }
            old.origin.layoutX += dx
            old.origin.layoutY += dy
            old.origin.pixelX += dpx
            old.origin.pixelY += dpy
            child.grid = old
            if child.scroll != nil {
                if isApplying { scrollFitOwed.insert(child.id) } else { child.fitScroll() }
                continue
            }
            if !shiftWholePixel(of: child, dx: dx, dy: dy, dpx: dpx, dpy: dpy, scale: scale) {
                return false
            }
        }
        return true
    }

    /// A frame layout sent for `v`, drawn on the grid; a box whose origin
    /// moves moves its children's edges with it.
    func applyFrame(_ v: NodeView, _ rect: CGRect) {
        let place = gridPlace(v, rect)
        let old = v.grid
        let moved = place.origin != old?.origin
        let labelClip = v.isParagraph ? v.prepareLabelMove(to: place) : nil
        var skipRegrid = false
        v.grid = place
        if moved, let prev = old, stickies.isEmpty, !v.hasFrameOutset, v.arrangeShift == .zero,
           Self.wholePixelShift(from: prev.origin, to: place.origin) {
            let dx = place.origin.layoutX - prev.origin.layoutX
            let dy = place.origin.layoutY - prev.origin.layoutY
            let dpx = place.origin.pixelX - prev.origin.pixelX
            let dpy = place.origin.pixelY - prev.origin.pixelY
            if v.scroll != nil || shiftWholePixel(of: v, dx: dx, dy: dy, dpx: dpx, dpy: dpy, scale: place.origin.scale) {
                skipRegrid = true
            }
        }
        defer { if moved && !skipRegrid { if isApplying { gridMoved.append(v) } else { regridChildren(of: v) } } }
        let frame = v.frameInScrollDocument(place.drawn)
        if flightHost.frame(v.id, frame) { return }
        // A host that places the box is given layout's frame, as before the grid.
        let laid = v.frameInScrollDocument(rect)
        var deferCover = false
        if let cell = v.superview as? DataTableCell { cell.place() }
        else if !dialogs.frame(v, laid) && !menus.frame(v, laid) && !tables.frame(v, laid) {
            deferCover = isApplying && v.surface == nil && v.field == nil && v.textArea == nil
                && (v.hasFrameOutset || (v.scroll != nil && ownerTerms.terms[v.id] != nil))
            if deferCover {
                ownerTerms.noteCoverDirty(v.id)
            } else {
                // A box is drawn past its frame by its reach and ancestor cover, its children where layout put them (LLP 1123 D13)
                let reached = v.reached(place)
                let wantOrigin = reached?.origin ?? .zero
                v.frame = reached.map { v.frameInScrollDocument($0.frame) } ?? frame
                if let labelClip { v.finishLabelMove(previousClip: labelClip) }
                if v.bounds.origin != wantOrigin {
                    v.setBoundsOrigin(wantOrigin)
                    if v.hasBoxPaint || v.clipsToBounds || v.clipBox != nil || v.scroll != nil || v.boxExtension != nil { v.applyClipRadius() }
                }
                if v.hasFrameOutset || v.parentNode.map({ !NSEdgeInsetsEqual($0.cover, NSEdgeInsetsZero) }) == true {
                    if isApplying { ownerTerms.noteCoverDirty(v.id) } else { v.syncAncestorsCover() }
                }
            }
        }
        if !deferCover {
            v.arrangeShift = .zero
            v.textRasterGeometryChanged()
            if !(isApplying && ownerTerms.terms[v.id] != nil), let sv = v.scroll {
                let sf = v.scrollFrame
                if sv.frame != sf { sv.frame = sf }
            }
            ScrollportBars.raise(in: v); fixedOverlay.raise(in: v)
            v.layoutField()
            v.layoutTextArea()
            v.metal?.frame = v.laidOutBox
            v.overlay?.frame = v.laidOutBox
            v.placeExtension()
            v.placeWeb()
            v.applyShadow()
            if v.scroll != nil { if isApplying { scrollFitOwed.insert(v.id) } else { v.fitScroll() } }
            v.applyTransform()
            if v.surface != nil { v.applySurface() } // its size is the laid-out one plus `layoutResize`
            v.layoutContent()
            if v.columnRulesLayer != nil { v.layoutColumnRules() }
            stickies.regridded(v.id)
        } else if v.scroll != nil {
            scrollFitOwed.insert(v.id)
        }
        if v.kind == "image" {
            v.hasPresenterFrame = true
            if v.hasLayoutBox, v.laidOutBox.width <= 0 || v.laidOutBox.height <= 0, v.flightLook == nil { session?.rasters?.resized(v) }
        }
    }

    /// `parent`'s children drawn again from its origin: those whose drawn
    /// frame changes, and theirs in turn.
    func regridChildren(of parent: NodeView) {
        func regrid(_ children: [NSView], origin: GridOrigin) {
            let scale = gridScale(under: origin)
            for case let child as NodeView in children {
                guard let old = child.grid else { continue }
                let direct = !hostPlaces(child) && flightHost.slot(of: child) == nil
                let place = direct
                    ? PixelGrid.place(old.layout, in: origin, scale: scale)
                    : gridPlace(child, old.layout)
                guard place != old else { continue }
                // Drawn where it was in its parent (which moved by whole pixels) at the same scale,
                // with no reach/cover outset or arrange shift: keep the view's frame and only advance its
                // grid origin for descendants.
                let dx = place.origin.layoutX - old.origin.layoutX
                let dy = place.origin.layoutY - old.origin.layoutY
                let wholeShift = abs(dx * scale - CGFloat(place.origin.pixelX - old.origin.pixelX)) < 1e-6
                    && abs(dy * scale - CGFloat(place.origin.pixelY - old.origin.pixelY)) < 1e-6
                if direct && wholeShift && place.drawn == old.drawn && place.origin.scale == old.origin.scale
                    && !child.hasFrameOutset && child.arrangeShift == .zero && !child.gradientFixed {
                    child.grid = place
                    if child.isParagraph { child.labelMovedByAncestor() }
                    if child.scroll != nil { if isApplying { scrollFitOwed.insert(child.id) } else { child.fitScroll() } }
                    stickies.regridded(child.id)
                    regridChildren(of: child)
                    continue
                }
                applyFrame(child, old.layout)
            }
        }
        regrid(parent.container.subviews, origin: fixedOverlay.gridOrigin(above: parent.container) ?? parent.contentGridOrigin)
        if let holder = ScrollportBars.holders.object(forKey: parent) {
            regrid(holder.subviews, origin: parent.grid?.origin ?? .zero)
        }
    }

    /// The children of the boxes a batch moved, drawn again once its ops
    /// are applied, shallowest first: a child's own frame op may have placed
    /// it before its parent's, and each box is then placed from its parent's
    /// final origin once, not once for each ancestor that moved.
    func regridMoved() {
        func depth(_ v: NSView) -> Int { var d = 0, s = v.superview; while let x = s { d += 1; s = x.superview }; return d }
        while !gridMoved.isEmpty {
            var seen = Set<ObjectIdentifier>()
            let round = gridMoved.filter { seen.insert(ObjectIdentifier($0)).inserted }.map { ($0, depth($0)) }.sorted { $0.1 < $1.1 }
            gridMoved = []
            for (v, _) in round where v.grid != nil { regridChildren(of: v) }
        }
        flightHost.regridSlots()
    }


    /// Every box drawn again on a new grid (another display's backing scale,
    /// another page zoom), parents first; a flying view is placed from its
    /// slot, and a scroller's extent follows its frame (`fitScroll`).
    func regridAll() {
        textWorkNeedsScan = true
        func depth(_ v: NSView) -> Int { var d = 0, s = v.superview; while let x = s { d += 1; s = x.superview }; return d }
        for (v, _) in views.values.map({ ($0, depth($0)) }).sorted(by: { $0.1 < $1.1 }) {
            if v.layerBoxEligible && v.hasBoxPaint { v.layerPaintCache = nil; v.needsDisplay = true }
            if let layout = v.grid?.layout { applyFrame(v, layout) }
        }
        regridMoved()
    }

    /// `view`, newly among its parent's children (or the roots), drawn from there.
    package func regrid(_ view: NodeView) {
        guard let old = view.grid, gridPlace(view, old.layout) != old else { return }
        applyFrame(view, old.layout)
    }
}
extension NodeView {
    /// How far below its drawn top layout put this box: the part of its
    /// absolute position the grid rounded away, under half a device pixel.
    /// Its paragraph is placed from layout's top, and each baseline rounds
    /// at its place on the page (`TextEngine.paintedLine`), as Chromium
    /// rounds it, not at its place in a box the grid moved.
    var gridDrop: CGFloat {
        grid?.baselineDrop ?? 0
    }
}
#endif
