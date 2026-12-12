// @ref LLP 1123 D1 — while a native container owns the screen, the
// session's document is mounted outside the viewport's implicit scroll view.
// A scroll view above a container changes where UIKit places its bars: inside one (the
// session's viewport), a bar's search field stays in its column behind the
// keys, where a hand-built app's rises above them and spans a split (iOS
// 27.1, measured with the split moved into an empty `UIScrollView` and into
// a plain view). The viewport stays the document's coordinate space; the
// mount takes its place, frame and bounds alike, so every conversion
// through the viewport holds. An authored scroller still holds the native
// container and gives it the author's box (LLP 1115 D1).
#if os(iOS) || os(tvOS)
import UIKit

/// The document's mount while a native container owns the screen: in the
/// viewport's place, transparent to a touch on nothing, and answering
/// UIKit's focus search as the viewport does. The document covers the session
/// view, so the page has no bands past its area (`Presenter.pageMargins`).
package final class DocumentMount: UIView {
    #if os(tvOS)
    package override init(frame: CGRect) {
        super.init(frame: frame)
        // Empty until `hostDocument(fixed: true)` mounts `root` here; staying hidden
        // prevents tvOS's focus engine from treating this sibling over `viewport` as
        // visually occluding every focusable control in the document (#4040).
        isHidden = true
    }
    package required init?(coder: NSCoder) { nil }
    @available(tvOS 18.0, *)
    package override var isTransparentFocusItem: Bool { true }
    #endif
    package override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let hit = super.hitTest(point, with: event)
        return hit === self ? nil : hit
    }
    #if !os(tvOS)
    package override func focusItems(in rect: CGRect) -> [any UIFocusItem] { FocusSearch.items(self, in: rect) }
    #endif
}

extension Presenter {
    /// Whether the document is in its mount, under a native container.
    var documentFixed: Bool { root.superview === documentMount }

    /// The view the document is mounted in, which what is drawn over it joins.
    package var documentHost: UIView { documentFixed ? documentMount : viewport }

    /// Whether `view` is in the session's document, wherever its root is mounted.
    package func inDocument(_ view: UIView) -> Bool { view.isDescendant(of: viewport) || view.isDescendant(of: documentMount) || view.isDescendant(of: fixedOverlay.viewportHolder) }

    /// The document in the viewport, which scrolls it as a page, or (`fixed`)
    /// in its mount, where a native container's bars are UIKit's to place.
    package func hostDocument(fixed: Bool) {
        let host: UIView = fixed ? documentMount : viewport
        guard root.superview !== host else { return }
        #if os(tvOS)
        documentMount.isHidden = !fixed
        #endif
        host.addSubview(root)
        viewport.isScrollEnabled = !fixed
        // UIKit can keep the hidden edge effect's container views. The
        // viewport holds no document while the native container owns it.
        viewport.accessibilityElementsHidden = fixed
        if #available(iOS 26.0, tvOS 26.0, *) { viewport.topEdgeEffect.isHidden = fixed }
        placeDocumentMount()
        // A fixed document takes no keyboard range; a scrolling one does again.
        setKeyboardInset(keyboardInset)
        // What is drawn over the document, and what hears its touches, moves with it.
        menus.rehostPopovers()
        menus.observeTouches()
        #if os(tvOS)
        if let view = session?.view, let window = view.window {
            UIFocusSystem.focusSystem(for: window)?.requestFocusUpdate(to: view)
        }
        #endif
    }

    /// The mount in the viewport's place: its transform (the agent's own
    /// size), its frame and its bounds, offset included. The fixed holder
    /// covers the viewport unscrolled, its origin at the page's area's corner:
    /// the kernel lays what is fixed out in the area, where `fitDocument`
    /// places the root.
    func placeDocumentMount() {
        let mount = documentMount
        if mount.transform != viewport.transform { mount.transform = viewport.transform }
        if mount.bounds != viewport.bounds { mount.bounds = viewport.bounds }
        if mount.center != viewport.center { mount.center = viewport.center }
        if fixedOverlay.viewportHolder.superview != nil {
            placeViewportFixedHolder()
        }
    }

    func placeViewportFixedHolder() {
        let fixed = fixedOverlay.viewportHolder, m = pageMargins
        let fixedBounds = CGRect(origin: CGPoint(x: -m.left, y: -m.top), size: viewport.bounds.size)
        if fixed.transform != viewport.transform { fixed.transform = viewport.transform }
        if fixed.bounds != fixedBounds { fixed.bounds = fixedBounds }
        if fixed.center != viewport.center { fixed.center = viewport.center }
    }

    /// Writes `amount` as the session viewport's visual-viewport keyboard inset through D14's writer (LLP 1123).
    func applyViewportKeyboardInset(_ amount: CGFloat) {
        let owner = viewport.superview ?? viewport
        if amount > 0 {
            pinnedRoom.adoptImplicit(viewport, in: owner)
        } else if viewport.writtenWhole || documentFixed || dialogs.top != nil || keyboardTop == nil {
            pinnedRoom.clearImplicit(viewport)
        }
        ScrollInsetsIOS.writeImplicitKeyboard(viewport, in: owner, amount: amount)
    }

    /// Whether any descendant scroller of `route` already holds a non-zero kernel keyboard term
    /// (`RouteController.fitContentViewport` paired-search fallback check).
    package func hasKeyboardScroller(in route: NodeView) -> Bool {
        scrollers.contains { id in
            guard let node = views[id], node.isDescendant(of: route) else { return false }
            return (node.extras?.scrollTerms?.keyboard[2] ?? 0) > 0
        }
    }
}

#endif
