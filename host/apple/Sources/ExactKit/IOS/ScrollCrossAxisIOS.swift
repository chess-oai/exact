#if os(iOS) || os(tvOS)
import UIKit

extension ScrollView {
    /// The side bands its content's layout clears (`crossClearance`), top right bottom left.
    package var consumedBand: [CGFloat] { crossAxisX ? [0, crossClearance.right, 0, crossClearance.left] : [0, 0, 0, 0] }
    /// Whether it clears side bands in its content's layout: as the kernel's terms say, unless it zooms.
    func acceptsCrossAxisX(terms: ScrollTerms) -> Bool {
        content != nil && terms.crossAxisX && scrollingNode?.extras?.zoom == nil
    }
    /// Sets cross-axis mode and the side clearance its content's bounds origin applies (`fitContent`). The content's
    /// width follows the mode (`NodeView.scrollContentWidth(for:)`): in a batch it is fitted as the batch writes the
    /// scroller's terms, else at once.
    package func setCrossAxis(_ enabled: Bool, left: CGFloat, right: CGFloat, batched: Bool = false) {
        let mode = enabled && content != nil
        crossClearance = mode ? (max(0, left), max(0, right)) : (0, 0)
        guard crossAxisX != mode else { return }
        crossAxisX = mode
        guard let node = scrollingNode else { return }
        if batched, let presenter = node.presenter {
            if !presenter.collections.owns(node.id) { presenter.scrollFitOwed.insert(node.id) }
        } else {
            refitContentSize(for: node, force: true)
        }
    }
    #if DEBUG
    /// Fails at a lift where UIKit has a range on an axis the style hides that the kernel does not give it
    /// (`scroll_ranges`, LLP 1123 D14), where UIKit would coast along the axis behind `bounds`'s hold: a node's
    /// scroller whose content fits that axis, or a route's page viewport whose insets add range sideways. A page
    /// viewport's bottom keeps the keyboard's room on an axis it does not scroll, the range its reveal scrolls through.
    package func assertKernelRangeOnHiddenAxes() {
        if let node = scrollingNode, node.scroll === self {
            let port = portBetweenInsets
            if !scrollsX && contentSize.width > port.width + 0.5 && node.contentFit(self, vertical: false).fits
                || !scrollsY && contentSize.height > port.height + 0.5 && node.contentFit(self, vertical: true).fits {
                assertionFailure("node \(node.id)'s content fits an axis its style hides, yet UIKit has a range there: content \(contentSize), port \(port)")
            }
        } else if self is Viewport, !scrollsX {
            let i = adjustedContentInset
            if contentSize.width + i.left + i.right > max(bounds.width, contentSize.width) + 0.5 {
                assertionFailure("a page viewport's side insets give it a range on an axis it does not scroll: content \(contentSize), insets \(i)")
            }
        }
    }
    #endif
    /// `node` when this is its own scroll view. A route's viewport scrolls its document node, which can be a list with a
    /// scroll view of its own inside the viewport: the viewport is no scroll view of that list's.
    func ownNode(_ node: NodeView?) -> NodeView? { node.flatMap { $0.scroll === self ? $0 : nil } }
    /// Refits its node's content when cross-axis mode or the insets change: a plain scroller through `fitScroll()`, a list
    /// its width and, for a row list that does not scroll down, its height, since content that fits an axis the scroller
    /// does not scroll ends with the port the insets leave (`NodeView.scrollContentWidth(for:)`). A size held back for
    /// a scroll to the top (`NodeView.holdsSize`) is the one compared and refitted. With `force == false`, a plain
    /// scroller refits only when the target width changed, or the target height where it does not scroll down.
    func refitContentSize(for node: NodeView, force: Bool = false) {
        guard ownNode(node) != nil else { return }
        if let snap = node.presenter?.collections.snapshot(node.id) {
            let width: CGFloat
            if snap.horizontal {
                let content = node.laidOutContentBox(), origin = node.contentGridOrigin
                let right = node.layoutBounds.width - content.maxX
                width = max(node.scrollFloorWidth(self), PixelGrid.length(max(CGFloat(snap.extent) + content.minX + right, node.content.width), from: origin, vertical: false, scale: node.presenter?.gridScale ?? 1))
            } else {
                width = node.scrollContentWidth(for: self)
            }
            let held = node.heldSize ?? contentSize
            let size = CGSize(width: width, height: snap.horizontal && !scrollsY ? node.scrollContentHeight(for: self) : held.height)
            if !node.holdsSize(self, for: size), contentSize != size { contentSize = size }
        } else if node.presenter?.collections.owns(node.id) != true {
            let held = node.heldSize ?? contentSize
            let moved = abs(held.width - node.scrollContentWidth(for: self)) > 0.01
                || !scrollsY && abs(held.height - node.scrollContentHeight(for: self)) > 0.01
            if force || moved { node.fitScroll() }
        }
    }
}

extension UIScrollView {
    /// Side clearance consumed in layout by a cross-passing `ScrollView` or a native `BandConsumer`.
    var layoutConsumedBand: [CGFloat]? { (self as? ScrollView)?.consumedBand ?? (self as? BandConsumer)?.consumedBand }
}
#endif
