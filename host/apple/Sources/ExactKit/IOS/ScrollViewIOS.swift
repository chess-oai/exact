#if os(iOS) || os(tvOS)
import UIKit

/// A plain container: the document, a canvas's overlay (LLP 1014). Hit-
/// testable at alpha 0 — a canvas's children painted through its surface
/// composite at alpha 0 and must still take a tap, which UIKit's default
/// hit-test refuses below 0.01 — and transparent to a hit on nothing, so
/// the touch reaches what holds it (the canvas, the viewport).
package final class PlainView: UIView {
    #if os(tvOS)
    @available(tvOS 18.0, *)
    package override var isTransparentFocusItem: Bool { true }
    #endif
    package override func didAddSubview(_ subview: UIView) { super.didAddSubview(subview); settleAlone(); FocusSearch.joined(subview) }
    // Give a child left alone at depth 0 its depth back once a sublayer joins (`PaintOrder`): Core Animation lays a
    // layer out whenever its sublayers change, before the next update (CALayer.h `setNeedsLayout`)
    package override func layoutSubviews() {
        super.layoutSubviews()
        settleAlone()
    }
    package override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        // The document takes the page's bands too, where its edge scrollers reach (LLP 1130 D3).
        let m = (superview as? Viewport)?.pageMargins ?? .zero
        // A one-axis clip's box fits its children's paint, not their hit
        // slop: past the node it limits only the clipped axis. Its canvas
        // overlay leaves the clip to the canvas's own hit test. A layout
        // transition uses its shown padding edge.
        let inside: Bool
        if let node = parentNode, node.clipBox === self, node.clipsOneAxis || node.surface != nil {
            inside = node.reachesChildren(at: convert(point, to: node))
        } else {
            inside = canvasOverlayOwner?.clipsOneAxis == true
                || bounds.inset(by: UIEdgeInsets(top: -m.top, left: -m.left, bottom: -m.bottom, right: -m.right)).contains(point)
        }
        guard !isHidden, isUserInteractionEnabled, inside else { return nil }
        return NodeView.hitChildren(in: self, at: point, with: event)
    }
    package override var accessibilityElements: [Any]? {
        get { super.accessibilityElements ?? NodeView.emptyBoxAccessibility(in: self) }
        set { super.accessibilityElements = newValue }
    }
}

/// A scroll view D14's writer writes whole (`ScrollInsetsIOS.write`): Exact's `ScrollView` and a grouped list's
/// collection.
package protocol SafeIndicators: UIScrollView {
    /// Whether D14's writer has claimed the scroll view, from which it writes its content and indicator insets whole.
    var writtenWhole: Bool { get set }
    /// D14's writer with the inputs it last wrote the scroll view with (`ScrollInsetsIOS.write`), which it runs again in
    /// its layout after UIKit moves the band over it.
    var rewrite: (() -> Void)? { get set }
    /// What the scroll view held as the writer claimed it, which the writer gives back as it lets it go
    /// (`ScrollInsetsIOS.release`).
    var baseline: ScrollInsetsIOS.Baseline? { get set }
    /// What the writer last wrote, against which a development build checks what another hand changed
    /// (`RouteGeometry.ownedChanges`).
    var written: ScrollInsetsIOS.Baseline? { get set }
    /// Clears a queued layout-pass rewrite after a fresh `ScrollInsetsIOS.write` has just run.
    func clearPendingRewrite()
    /// Whether a layout-pass D14 rewrite is queued (`safeAreaInsetsDidChange` fired and layout has not rewritten yet).
    var hasPendingRewrite: Bool { get }
    /// Queues `rewrite` for the scroll view's next layout pass.
    func scheduleRewrite()
    /// Depth of active terms reach settlement suppressing nested stale `rewrite?()` calls before `writeTermsInsets`.
    var rewriteSuppressionDepth: Int { get set }
}

extension SafeIndicators {
    package func suppressingRewrite(_ work: () -> Void) {
        rewriteSuppressionDepth += 1
        defer { rewriteSuppressionDepth -= 1 }
        work()
    }
}

/// The view a node's scroller holds the node's children in (`NodeView.container`): UIKit lays a scroll view out in each
/// frame it moves, and that pass does work for each of the scroll view's direct subviews, so the children go under this
/// one view. It sits at the content's origin, as large as the content on an axis a person scrolls and as the port on
/// one the style hides or where the content is smaller (`ScrollView.fitContent`), and never moves; it draws nothing; a
/// touch reaches its children as the scroll view's own walk does (`NodeView.hitChildren`), past its bounds too, as a
/// row's hit slop may lie. UIKit's views a press or a lift puts beside its children are kept over the ranked ones
/// (`keepPlatformViewsOver`).
/// A child's own UIKit safe area, where the scroller hands its insets on (its adjustment off), is its place against the
/// content's edges, as in a UIKit scroll view whose content is one view, not against the port as it scrolls.
package final class ScrollContent: UIView {
    package override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = false
        backgroundColor = nil
    }
    required init?(coder: NSCoder) { nil }
    /// The scroll view it is in, which made it (`ScrollView.holdChildren`).
    package fileprivate(set) weak var scroll: ScrollView?
    package override func didAddSubview(_ subview: UIView) {
        super.didAddSubview(subview)
        FocusSearch.joined(subview)
        keepPlatformViewsOver()
    }
    package override func layoutSubviews() {
        super.layoutSubviews()
        keepPlatformViewsOver()
    }
    package override func point(inside point: CGPoint, with event: UIEvent?) -> Bool { true }
    package override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        guard isHitTestVisible, isUserInteractionEnabled else { return nil }
        return NodeView.hitChildren(in: self, at: point, with: event)
    }
    /// The navigation's lifted routes beside the node's children when the node is the navigation's root
    /// (`ownerMount`), else the children with each empty box's own
    package override var accessibilityElements: [Any]? {
        get {
            super.accessibilityElements ?? scroll?.scrollingNode?.presenter?.navigation.lifted?.accessibilityElements(of: self)
                ?? NodeView.emptyBoxAccessibility(in: self)
        }
        set { super.accessibilityElements = newValue }
    }
    package override func didMoveToSuperview() {
        super.didMoveToSuperview()
        NodeView.textRasterAncestryChanged(self)
        NodeView.extensionsUnder(self)
        NodeView.textGeometry &+= 1
        ScrollMembership.epoch &+= 1
        NodeView.scrollLayoutEpoch &+= 1
    }
}

extension UIView {
    /// The scroll view this view holds a node scroller's children for: itself, or the one its content view is in
    /// (`ScrollContent`). Ask it of a holder instead of whether the holder is a scroll view.
    package var scrollHolder: ScrollView? { self as? ScrollView ?? (self as? ScrollContent)?.scroll }
}

/// A scroll container — the viewport over the document, and a node whose
/// effective `overflow` scrolls. The platform pans it (LLP 1002 D4: scroll
/// always wins; UIKit does not chain a pan out of a nested scroll view at
/// its edge). Which axes it scrolls comes from the node's rows; a tap's
/// wheel (the agent's) applies the web's chaining rule itself
/// (`AgentIOS.swift`).
package class ScrollView: UIScrollView, SafeIndicators {
    package override init(frame: CGRect) { super.init(frame: frame); addGestureRecognizer(TouchStampRecognizer()) }
    required init?(coder: NSCoder) { fatalError() }
    var scrollingNode: NodeView? { parentNode ?? (self as? Viewport)?.documentNode }
    #if os(iOS)
    var pullingBars: [ObjectIdentifier: ControlBars.Weak] = [:]
    #endif
    /// Where a node's scroller holds the node's children (`holdChildren`); nil on a viewport, whose document is one view.
    package private(set) var content: ScrollContent?
    /// Whether this vertical scroller clears horizontal side bands in its content's layout instead of with a horizontal
    /// `contentInset` and `contentOffset.x` (`ScrollTerms.crossAxisX`).
    package internal(set) var crossAxisX = false
    /// The side bands it clears while `crossAxisX`: `content`'s bounds origin moves its children past the left one.
    package internal(set) var crossClearance: (left: CGFloat, right: CGFloat) = (0, 0) {
        didSet { if crossClearance != oldValue { fitContent() } }
    }
    /// Makes `content`, under the views UIKit adds later: its indicators, its edge effects, a refresh control, which it
    /// puts under the content.
    package func holdChildren() {
        guard content == nil else { return }
        let view = ScrollContent(frame: .zero)
        view.scroll = self
        insertSubview(view, at: 0)
        content = view
        fitContent()
    }
    /// How far `content`'s origin is shifted into positive UIKit content coordinates
    /// (`>= 0`) so reversed overflow (`column-reverse`, `row-reverse`, RTL) lies in `0..<contentSize`.
    package var contentShift = CGPoint.zero { didSet { if contentShift != oldValue { fitContent() } } }
    /// The borders its frame leaves out at its node's padding box (`NodeView.syncScrollPort`), none at the border box:
    /// `content`'s bounds origin takes the start ones, so the children stay in the node's border-box coordinates.
    package internal(set) var portInset = UIEdgeInsets.zero { didSet { if portInset != oldValue { fitContent() } } }
    /// Whether its offset stays where it is through UIKit's writes, while the port moves (`NodeView.syncScrollPort`).
    var holdsOffset = false
    private var lastFittedContent: (CGSize, CGSize, CGPoint, Bool, Bool)?
    /// `content` at the content's extent, the port's where the content is smaller or the style hides the axis: a
    /// child's UIKit safe area is its place against these edges, and the kernel, carrying a side band to the content,
    /// takes the content of an axis that only clips to end with the port (`scroll_ranges`, `kernel/src/scroll_extent.rs`).
    /// Its bounds origin shifts reversed content (`contentShift`) and clears a side band (`crossClearance`), as UIKit
    /// shifts a view's subviews, so UIKit's safe area reaches a child that reaches into the band.
    private func fitContent() {
        guard let content else { return }
        let bSize = bounds.size, cSize = contentSize
        let origin = CGPoint(x: portInset.left - contentShift.x - crossClearance.left, y: portInset.top - contentShift.y)
        let fit = (bSize, cSize, origin, scrollsX, scrollsY)
        if let lastFittedContent, lastFittedContent == fit { return }
        lastFittedContent = fit
        let extent = CGRect(x: 0, y: 0, width: scrollsX ? max(bSize.width, cSize.width) : bSize.width,
                            height: scrollsY ? max(bSize.height, cSize.height) : bSize.height)
        if content.frame != extent { content.frame = extent }
        guard content.bounds.origin != origin else { return }
        // Moved as the node's offset is (`bounds`): placed at once where the last frame did not show the node
        guard let node = scrollingNode else { return content.bounds.origin = origin }
        node.moveOrPlace { content.bounds.origin = origin }
    }
    #if DEBUG
    package override func didAddSubview(_ subview: UIView) {
        super.didAddSubview(subview)
        // Each view directly here costs UIKit's pass over the scroll view in every frame it moves (`ScrollContent`)
        if content != nil, subview is NodeView { assertionFailure("node \((subview as! NodeView).id) was added to a scroll view, not its content view") }
    }
    #endif
    /// Where it last came to rest, and a re-snap it owes (`ScrollSnapIOS.swift`).
    var snap = ScrollSnap.State()
    /// UIKit's paging is on because its snap is a pager's (`ScrollSnapIOS.swift`).
    package internal(set) var snapPages = false
    package override func layoutSubviews() {
        super.layoutSubviews()
        // Re-entry during terms reach settlement loses nothing: `writeTermsInsets` writes the settled terms next.
        if rewriteOwed, window != nil, rewriteSuppressionDepth == 0 { rewriteOwed = false; rewrite?() }
        fitContent() // the port's size may have changed
        SafeAreaSteps.react(self) { [weak self] in self?.settlePort() }
        syncIndicators()
        if content == nil { keepPlatformViewsOver() }
        holdPaddingClip()
    }
    /// Its node's padding edge, in the node's coordinates, while a border puts that edge inside the scroll view
    /// (`NodeView.syncScrollCorner`), `inset` from its sides by the border's widths. It masks the layer, whose
    /// coordinates scroll with the bounds, so each layout, which UIKit runs as the bounds move, puts it back over
    /// the node's box, in that layout's own transaction and with no animation of its own. The mask cuts everything
    /// in the layer, UIKit's scroll indicators too, which lie at the scroll view's edge: they keep inside it by the
    /// same widths (`paddingInset`), between the border and the padding edge, where
    /// [CSS has a scrollbar](https://drafts.csswg.org/css-overflow-3/#scrollbar-gutter-property).
    private var paddingClip: CAShapeLayer?
    func clip(toPaddingEdge edge: CGPath?, inset: UIEdgeInsets) {
        guard let edge else {
            if let clip = paddingClip, layer.mask === clip { layer.mask = nil }
            paddingClip = nil
            return paddingInset = .zero
        }
        let clip = paddingClip ?? CAShapeLayer()
        if paddingClip == nil {
            clip.anchorPoint = .zero
            clip.fillColor = CGColor(gray: 1, alpha: 1)
            // It is where the scroll is at once: a layer no view owns would ease to each new position.
            clip.actions = ["position": NSNull(), "path": NSNull()]
            paddingClip = clip
        }
        if clip.path != edge { clip.path = edge }
        if layer.mask !== clip { layer.mask = clip }
        holdPaddingClip()
        paddingInset = inset
    }
    func holdPaddingClip() {
        guard paddingClip != nil || layer.mask != nil else { return }
        let origin = CGPoint(x: bounds.minX - frame.minX, y: bounds.minY - frame.minY)
        if let clip = paddingClip, layer.mask === clip {
            if clip.position != origin { clip.position = origin }
        } else if let surface = scrollingNode?.surface?.clip, layer.mask === surface, surface.frame.origin != origin {
            CATransaction.begin(); CATransaction.setDisableActions(true)
            surface.frame.origin = origin
            CATransaction.commit()
        }
    }
    /// Depth of active terms reach settlement suppressing nested stale `rewrite?()` calls before `writeTermsInsets`.
    package var rewriteSuppressionDepth = 0
    #if DEBUG
    package var hasPaddingClip: Bool { paddingClip != nil }
    package var isRewriteOwed: Bool { rewriteOwed }
    #endif
    /// What the padding edge's mask adds to both indicators' insets on each side: the border's widths while it
    /// masks, else none. It moves as a difference, as the keyboard's and a page band's terms do
    /// (`KeyboardAvoidanceIOS.swift`, `PageEdgesIOS.swift`), so each leaves the others' in place and the insets are
    /// as they were once the border goes. Once D14's writer writes the insets whole, the mask is its floor and a
    /// change writes them again (`ScrollInsetsIOS.write`).
    var paddingInset = UIEdgeInsets.zero {
        didSet {
            guard paddingInset != oldValue else { return }
            guard !writtenWhole else {
                // Re-entry during terms reach settlement loses nothing: `writeTermsInsets` writes the settled
                // `ScrollTerms` and updated `paddingInset` immediately after `syncScrollCorner()`.
                if rewriteSuppressionDepth == 0 { rewrite?() }
                return
            }
            let moved = UIEdgeInsets(top: paddingInset.top - oldValue.top, left: paddingInset.left - oldValue.left,
                                     bottom: paddingInset.bottom - oldValue.bottom, right: paddingInset.right - oldValue.right)
            verticalScrollIndicatorInsets = verticalScrollIndicatorInsets.adding(moved)
            horizontalScrollIndicatorInsets = horizontalScrollIndicatorInsets.adding(moved)
        }
    }
    package var writtenWhole = false
    /// D14's writer with the inputs it last wrote this scroll view with (`ScrollInsetsIOS.write`).
    package var rewrite: (() -> Void)?
    /// Same rewrite closure returning whether the write ran (`false` if detached or owner gone).
    package var rewriteApplied: (() -> Bool)?
    package var baseline: ScrollInsetsIOS.Baseline?
    package var written: ScrollInsetsIOS.Baseline?
    /// Extra bottom reveal room held by `PinnedRoom` for a host-owned scroll view not mounted as a
    /// node's scroller (`self is Viewport || scrollingNode == nil`, such as `Presenter.viewport`,
    /// `RouteController.contentViewport`, or `DialogSheetController.scroller`), kept out of its
    /// alignment port (`implicitPortInsets`).
    package var implicitRevealRoom: CGFloat = 0
    #if EXACT_INSPECT
    package override var automaticallyAdjustsScrollIndicatorInsets: Bool {
        didSet { ScrollInsetsIOS.claimed(self, of: scrollingNode, "automaticallyAdjustsScrollIndicatorInsets", oldValue != automaticallyAdjustsScrollIndicatorInsets) }
    }
    package override var contentInset: UIEdgeInsets { didSet { ScrollInsetsIOS.claimed(self, of: scrollingNode, "contentInset", oldValue != contentInset) } }
    package override var contentInsetAdjustmentBehavior: UIScrollView.ContentInsetAdjustmentBehavior {
        didSet { ScrollInsetsIOS.claimed(self, of: scrollingNode, "contentInsetAdjustmentBehavior", oldValue != contentInsetAdjustmentBehavior) }
    }
    package override var verticalScrollIndicatorInsets: UIEdgeInsets {
        didSet { ScrollInsetsIOS.claimed(self, of: scrollingNode, "verticalScrollIndicatorInsets", oldValue != verticalScrollIndicatorInsets) }
    }
    package override var horizontalScrollIndicatorInsets: UIEdgeInsets {
        didSet { ScrollInsetsIOS.claimed(self, of: scrollingNode, "horizontalScrollIndicatorInsets", oldValue != horizontalScrollIndicatorInsets) }
    }
    #endif
    package override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        // UIKit moved the band over it: the writer measures it anew with the same terms in its layout, once UIKit has
        // settled the adjustment that follows the band, not while UIKit is still handing the band down
        scheduleRewrite()
    }
    package func scheduleRewrite() {
        // Re-entry during terms reach settlement loses nothing: `writeTermsInsets` writes the settled terms next.
        guard writtenWhole, rewrite != nil, rewriteSuppressionDepth == 0 else { return }
        rewriteOwed = true
        if window != nil { setNeedsLayout() }
    }
    package func clearPendingRewrite() { rewriteOwed = false }
    package var hasPendingRewrite: Bool { rewriteOwed && rewrite != nil && window != nil }
    private var rewriteOwed = false, platformAdjustment = UIEdgeInsets.zero
    #if os(iOS)
    package override func didMoveToWindow() {
        super.didMoveToWindow()
        // The writer skips a scroller out of a window: it writes one that enters a window now, or with the batch's others
        guard window != nil else { return }
        if let node = scrollingNode, node.scroll === self { node.writeKeptTerms() }
        else { scheduleRewrite() }
    }
    #endif
    /// UIKit exposes an indicator and its thumb to accessibility even when
    /// the axis has no range. Keep the requested visibility across resizes
    /// and content changes, including CSS `none` and native hatch writes.
    private var horizontalIndicator = true, verticalIndicator = true
    private var lastIndicators: (size: CGSize, content: CGSize, inset: UIEdgeInsets, flags: UInt8)?
    package override var showsHorizontalScrollIndicator: Bool {
        get { super.showsHorizontalScrollIndicator }
        set { horizontalIndicator = newValue; lastIndicators = nil; syncIndicators() }
    }
    package override var showsVerticalScrollIndicator: Bool {
        get { super.showsVerticalScrollIndicator }
        set { verticalIndicator = newValue; lastIndicators = nil; syncIndicators() }
    }
    private func syncIndicators() {
        let inset = adjustedContentInset, bSize = bounds.size, cSize = contentSize
        let flags: UInt8 = (horizontalIndicator ? 1 : 0) | (verticalIndicator ? 2 : 0)
            | (scrollsX ? 4 : 0) | (scrollsY ? 8 : 0) | (isScrollEnabled ? 16 : 0)
        if let last = lastIndicators, last.size == bSize, last.content == cSize, last.inset == inset, last.flags == flags { return }
        lastIndicators = (bSize, cSize, inset, flags)
        let x = horizontalIndicator && scrollsX && isScrollEnabled && cSize.width + inset.left + inset.right > bSize.width + 0.5
        let y = verticalIndicator && scrollsY && isScrollEnabled && cSize.height + inset.top + inset.bottom > bSize.height + 0.5
        if super.showsHorizontalScrollIndicator != x { super.showsHorizontalScrollIndicator = x }
        if super.showsVerticalScrollIndicator != y { super.showsVerticalScrollIndicator = y }
    }
    package override var contentSize: CGSize {
        didSet {
            guard contentSize != oldValue else { return }
            fitContent()
            syncIndicators()
            // Judge a list that holds no end under geometry it has kept, which content that shrinks to its offset puts at
            // its end with no scroll; a held end stays, since only the runner's corrections follow growth (`heldEnd`), and
            // a port never kept waits for its first scroll or batch to take its geometry
            if endContent == nil, settled.size != .zero { judgeEnd() }
        }
    }
    package override var isScrollEnabled: Bool { didSet { if isScrollEnabled != oldValue { setNeedsLayout() } } }
    /// VoiceOver's scroll is the reader's, as a drag is, and supersedes a position Exact carries (`dropCarriedScroll`)
    package override func accessibilityScroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
        switch direction {
        case .left, .right: guard scrollsX else { return false }
        case .up, .down: guard scrollsY else { return false }
        default: break
        }
        scrollingNode?.dropCarriedScroll()
        return super.accessibilityScroll(direction)
    }
    /// The offset of a node's scroller or a route's viewport, which UIKit
    /// itself also sets (keeping it at the start as a safe area reaches the
    /// scroller and insets it): inside an animation UIKit has open it moves
    /// only if the last frame showed the node (`Presenter.moveOrPlace`). The
    /// session's viewport has no node and moves as UIKit sets it.
    package override var bounds: CGRect {
        get { super.bounds }
        set {
            let old = super.bounds
            var newValue = newValue
            if Self.suppressesFocusScroll || holdsOffset { newValue.origin = old.origin }
            // A person's scroll leaves an axis the style hides where it is (CSS `overflow: hidden` scrolls from a
            // script alone): UIKit's writes through a drag and its coast, a bounce off that axis's end among them,
            // keep the offset there, and the host's own land (`writingOffset`). Only inside the axis's range: UIKit's
            // clamp as the range shrinks, and its bounce back at the lift, bring an offset left outside it in.
            if holdsHiddenAxes {
                let i = adjustedContentInset
                let inside = { (at: CGFloat, low: CGFloat, high: CGFloat) in at >= low - 0.5 && at <= max(low, high) + 0.5 }
                if !scrollsX, inside(old.origin.x, -i.left, contentSize.width + i.right - newValue.width) { newValue.origin.x = old.origin.x }
                if !scrollsY, inside(old.origin.y, -i.top, contentSize.height + i.bottom - newValue.height) { newValue.origin.y = old.origin.y }
            }
            guard old != newValue else { return }
            if !NodeView.probingScroll {
                if settled.size != .zero, scrollsItself || (adjustedContentInset == settled.inset && newValue.size == settled.size) {
                    if old.origin.y != newValue.origin.y { restedAtStart = adjustedContentInset.top > 0 && newValue.origin.y <= 0.5 - adjustedContentInset.top }
                    if old.origin.x != newValue.origin.x { settledReversedX = reversedXAnchor(newValue.origin.x, adjustedContentInset, newValue.width) }
                }
            }
            guard Presenter.animationMayBeOpen, let node = scrollingNode, let presenter = node.presenter else { return super.bounds = newValue }
            presenter.moveOrPlace(node) { super.bounds = newValue }
        }
    }
    /// The content height whose end the port rests at, while a list that keeps its end rests there (`judgeEnd`), else
    /// nil: the one fact every change of the port's geometry keeps (`settlePort`), where each writer judging from the
    /// offset it found would judge wrong once another writer had moved it (LLP 1010 §6.13).
    private(set) var endContent: CGFloat?
    /// The port's insets and size when its end and start rest state were last kept (`settlePort`, `kept(under:)`)
    private var settled = (inset: UIEdgeInsets.zero, size: CGSize.zero)
    /// Whether the port rested at its vertical start under `settled` (`adjustedContentInset.top > 0`)
    private var restedAtStart = false
    private var settledReversedX: (offset: CGFloat, right: CGFloat)?
    private func reversedXAnchor(_ x: CGFloat, _ inset: UIEdgeInsets, _ width: CGFloat) -> (offset: CGFloat, right: CGFloat)? {
        contentShift.x > 0 && width > 0 && contentSize.width > 0 ? (x, max(-inset.left, contentSize.width + inset.right - width)) : nil
    }

    /// The offset at which the held content's end rests under `inset`, or nil where no end is held: the end of the
    /// content it rested at the end of, clamped to the content's height, so the port follows no growth of its content
    /// itself; the runner's corrections do.
    package func heldEnd(under inset: UIEdgeInsets) -> CGFloat? {
        endContent.map { max(-inset.top, min($0, contentSize.height) + inset.bottom - bounds.height) }
    }

    /// Forgets the end and the kept geometry, as a pooled scroll view goes to another node (`recycleScroll`)
    package func forgetEnd() {
        endContent = nil
        settled = (.zero, .zero)
        restedAtStart = false; settledReversedX = nil
    }

    /// Resets D14, padding-mask, queued-rewrite, and non-D14 inset state before parking in `NodePool` (`recycleScroll`).
    package func resetForRecycle() {
        // Leaves cross-axis mode without refitting the node it leaves, whose content size is reset below
        (crossAxisX, crossClearance) = (false, (0, 0))
        ScrollInsetsIOS.release(self)
        clearPendingRewrite()
        suppressingRewrite { clip(toPaddingEdge: nil, inset: .zero) }
        portInset = .zero
        layer.cornerRadius = 0
        contentInset = .zero
        verticalScrollIndicatorInsets = .zero
        horizontalScrollIndicatorInsets = .zero
        contentInsetAdjustmentBehavior = .never
        automaticallyAdjustsScrollIndicatorInsets = true
        setContentOffset(.zero, animated: false)
        forgetEnd()
        contentSize = .zero
        contentShift = .zero
        implicitRevealRoom = 0
    }

    /// Judges whether the port rests at its content's end, only while its geometry is as last kept or the scroll view
    /// moves itself (the reader's drag, a fling, an animation): an offset moved as the insets or the bounds change
    /// (UIKit's adjustment for a bar's inset, a keeper's write) says nothing of where the reader is. `settledNow`
    /// judges after the caller kept the geometry (a batch's corrections).
    package func judgeEnd(settledNow: Bool = false) {
        guard !NodeView.probingScroll else { return }
        // A port never kept takes the geometry its first judge sees
        if settled.size == .zero { settled = (adjustedContentInset, bounds.size) }
        guard settledNow || scrollsItself || (adjustedContentInset == settled.inset && bounds.size == settled.size) else { return }
        restedAtStart = adjustedContentInset.top > 0 && contentOffset.y <= 0.5 - adjustedContentInset.top
        settledReversedX = reversedXAnchor(contentOffset.x, adjustedContentInset, bounds.width)
        guard endKeepingNode != nil else { return endContent = nil }
        endContent = !bounds.isEmpty && contentSize.height > 0 && contentOffset.y >= end(under: adjustedContentInset) - 1 ? contentSize.height : nil
    }

    /// Keeps the end (and a resting start across top-bar inset changes) across a change of the port's geometry
    /// before the frame is committed. Each layout, inset reaction and batch calls it, so no change waits for the
    /// writer that made it.
    package func settlePort() {
        guard !NodeView.probingScroll else { return }
        let now = (inset: adjustedContentInset, size: bounds.size)
        guard now.inset != settled.inset || now.size != settled.size else { return }
        let was = settled.inset
        let wasAtStart = restedAtStart, wasReversedX = settledReversedX
        let atEnd = restsAtEnd
        // A held end rises to grown content the port already rests at the end of under the geometry last kept: a follow
        // that moved it there while the geometry was changing judged nothing. It only raises an end already held, so a
        // reader away from the end is never taken for one at it
        if let held = endContent, contentSize.height > held, endKeepingNode != nil, !bounds.isEmpty,
           contentOffset.y >= max(-settled.inset.top, contentSize.height + settled.inset.bottom - settled.size.height) - 1 {
            endContent = contentSize.height
        } else if endContent == nil, let node = endKeepingNode, node.presenter?.collections.snapshot(node.id)?.atEnd == true,
                  !bounds.isEmpty, contentSize.height > 0, !scrollsItself {
            endContent = contentSize.height
        }
        settled = now
        // Drop the fact for a list that stopped keeping its end, what it held being of geometry it no longer keeps; not for
        // one detached from its node as it moves between parents
        if scrollingNode != nil, endKeepingNode == nil { endContent = nil }
        if keepsEnd, !scrollsItself, let end = heldEnd(under: now.inset) {
            let target = PixelGrid.offset(CGPoint(x: contentOffset.x, y: end), in: self)
            if !PixelGrid.same(contentOffset, target, in: self) { ScrollView.writingOffset { contentOffset = target } }
        } else if !atEnd, wasAtStart, was.top > 0, was.top != now.inset.top, !scrollsItself,
                  parentNode?.scrollUnderWay(self) != true {
            #if os(iOS)
            let refreshing = refreshControl?.isRefreshing == true
            #else
            let refreshing = false
            #endif
            if #available(iOS 17.4, tvOS 17.4, *), !refreshing {
                // Keep a scroller resting at its start pinned to `-now.inset.top` when the bar above changes height
                let target = PixelGrid.offset(CGPoint(x: contentOffset.x, y: -now.inset.top), in: self)
                if !PixelGrid.same(contentOffset, target, in: self) { ScrollView.writingOffset { contentOffset = target } }
            }
        }
        if let anchor = wasReversedX, contentShift.x > 0, was.left != now.inset.left || was.right != now.inset.right,
           !scrollsItself, parentNode?.scrollUnderWay(self) != true {
            let nowRight = max(-now.inset.left, contentSize.width + now.inset.right - now.size.width)
            let target = PixelGrid.offset(CGPoint(x: nowRight + (anchor.offset - anchor.right), y: contentOffset.y), in: self)
            if !PixelGrid.same(contentOffset, target, in: self) { ScrollView.writingOffset { contentOffset = target } }
        }
        restedAtStart = now.inset.top > 0 && contentOffset.y <= 0.5 - now.inset.top
        settledReversedX = reversedXAnchor(contentOffset.x, now.inset, now.size.width)
    }

    /// A list that opens at its end (`scroll-start: end`) or follows it, at
    /// its end, stays there as its insets change, as SwiftUI's
    /// `defaultScrollAnchor(.bottom)` keeps it; UIKit keeps the offset. A
    /// tab bar's inset reaches a grid after it opened at its newest row
    /// (r25's photos, at launch and as a viewer closes), and kept, the
    /// offset left that row under the bar.
    /// The end is kept once Exact's own writes to a controller above settle (LLP 1123 D11), so the
    /// list compares the insets from before the writes with the settled ones, not a step's.
    package override func adjustedContentInsetDidChange() {
        super.adjustedContentInsetDidChange()
        guard !NodeView.probingScroll else { return }
        let a = adjustedContentInset, c = contentInset
        let platform = UIEdgeInsets(top: a.top - c.top, left: a.left - c.left, bottom: a.bottom - c.bottom, right: a.right - c.right)
        if platform != platformAdjustment { platformAdjustment = platform; if ScrollInsetsIOS.writing == 0 { scheduleRewrite() } }
        setNeedsLayout()
        scrollingNode?.scrollInsetMoved(self)
        SafeAreaSteps.react(self) { [weak self] in self?.insetsSettled() }
        ControlBars.scrolled(self)
    }

    private func insetsSettled() {
        guard !NodeView.probingScroll else { return }
        if let node = scrollingNode, !node.scrollFrameDeferred { refitContentSize(for: node) }
        settlePort()
        // Queue a `scroll` event when port insets change without moving the offset (`clientHeight`)
        parentNode?.queueScrollEvent()
    }
    /// Whether it keeps its end as its insets change (`adjustedContentInsetDidChange`, and D14's writer, which moves
    /// the offset itself): a list that opens at its end or follows it, with content, not a horizontal collection, and
    /// not one whose author owns its scroll position.
    package var keepsEnd: Bool { keepsEnd(atRest: false) }
    /// `keepsEnd`, judged with `atRest` where UIKit reports the scroll view at rest and reports every animation it runs:
    /// then only the list's own scroll owns its position (`listOwnsScroll`), whatever records a reveal or a smooth write
    /// left behind.
    package func keepsEnd(atRest: Bool) -> Bool {
        guard let node = endKeepingNode else { return false }
        let owned = atRest ? node.listOwnsScroll : node.authorOwnsScroll(self)
        return contentSize.height > 0 && !owned
    }
    /// The node of a list that keeps its end: one that opens at its end or follows it, not a horizontal collection
    private var endKeepingNode: NodeView? {
        guard let node = parentNode, node.props["scrollStart"] == "end" || node.props["scrollFollowEnd"] == "true",
              node.presenter?.collections.snapshot(node.id)?.horizontal != true else { return nil }
        return node
    }
    /// The offset at which its content's end rests under `inset`.
    package func end(under inset: UIEdgeInsets) -> CGFloat { max(-inset.top, contentSize.height + inset.bottom - bounds.height) }
    /// Whether it keeps its end and rests there (`endContent`).
    package var restsAtEnd: Bool { restsAtEnd(atRest: false) }
    package func restsAtEnd(atRest: Bool) -> Bool { keepsEnd(atRest: atRest) && endContent != nil }
    /// Records that its offset is kept under `inset` at its present size, as D14's writer keeps it, so the reaction
    /// to the writer's insets keeps nothing again.
    package func kept(under inset: UIEdgeInsets) {
        settled = (inset, bounds.size)
        restedAtStart = inset.top > 0 && contentOffset.y <= 0.5 - inset.top
        settledReversedX = reversedXAnchor(contentOffset.x, inset, bounds.width)
    }
    package override var accessibilityElements: [Any]? {
        get {
            // A node's scroller leaves its children's list to its content view, which UIKit reads among its own views
            super.accessibilityElements ?? (content != nil ? nil : scrollingNode?.presenter?.navigation.lifted?.accessibilityElements(of: self)
                ?? NodeView.emptyBoxAccessibility(in: self))
        }
        set { super.accessibilityElements = newValue }
    }
    package override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        portInset == .zero ? super.point(inside: point, with: event) : portContains(point)
    }
    package override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        // UIView's own checks, without its walk of the subviews: the walk
        // below visits each of them, and walking twice at every nested
        // scroller made a touch on a list walk its rows four times.
        guard isHitTestVisible, isUserInteractionEnabled, self.point(inside: point, with: event) else { return nil }
        // The children are under `content`, whose own walk this one leads to
        if reachesContent(at: point), let child = NodeView.hitChildren(in: self, at: point, with: event) { return child }
        // A paragraph's scroller with nothing to scroll is its node, as on the
        // web, where a click on it bubbles to the button around it: a
        // `UIScrollView` keeps a touch from the responder chain. CSS makes one
        // beside every `overflow-x: hidden` (`overflow-y` computes to `auto`),
        // so a truncating title is one. A scroller holding nodes (a page) keeps
        // its blank ground: its bounce, and the tap there that ends editing.
        if !hasRange, !(content ?? self).subviews.contains(where: { $0 is NodeView }), let owner = parentNode { return owner }
        return self
    }

    /// Whether its content reaches past its port on an axis it scrolls, or a
    /// pull-to-refresh hangs above it.
    var hasRange: Bool {
        let inset = adjustedContentInset
        if scrollsX && contentSize.width + inset.left + inset.right > bounds.width + 0.5 { return true }
        if scrollsY && contentSize.height + inset.top + inset.bottom > bounds.height + 0.5 { return true }
        #if os(iOS)
        if refreshControl != nil { return true }
        #endif
        return false
    }

    package var scrollsX = true { didSet { if scrollsX != oldValue { setNeedsLayout() } } }
    package var scrollsY = true { didSet { if scrollsY != oldValue { setNeedsLayout() } } }

    /// How many of the host's own offset writes are under way (`writingOffset`).
    private static var offsetWrites = 0
    /// Runs the host's own write of a scroll view's offset: a script's scroll (a reveal, a `scrollLeft`) or the
    /// correction that keeps CSS's position as an inset or the content's origin moves. A person's scroll under way
    /// holds every other write off an axis the style hides (`bounds`), so a write that may land on one goes here.
    package static func writingOffset(_ write: () -> Void) {
        offsetWrites += 1
        defer { offsetWrites -= 1 }
        write()
    }
    private static var focusScrollSuppressed = 0
    package static var suppressesFocusScroll: Bool { focusScrollSuppressed > 0 && offsetWrites == 0 }
    package static func suppressingFocusScroll<R>(_ body: () -> R) -> R {
        focusScrollSuppressed += 1; defer { focusScrollSuppressed -= 1 }; return body()
    }
    package static func pauseFocusScrollSuppression() -> Int {
        let saved = focusScrollSuppressed
        focusScrollSuppressed = 0
        return saved
    }
    package static func resumeFocusScrollSuppression(_ saved: Int) { focusScrollSuppressed = saved }
    package static func allowingFocusScroll<R>(_ body: () -> R) -> R {
        let saved = pauseFocusScrollSuppression()
        defer { resumeFocusScrollSuppression(saved) }
        return body()
    }
    package override func scrollRectToVisible(_ rect: CGRect, animated: Bool) {
        if !Self.suppressesFocusScroll { super.scrollRectToVisible(rect, animated: animated) }
    }
    package override func setContentOffset(_ contentOffset: CGPoint, animated: Bool) {
        if !Self.suppressesFocusScroll { super.setContentOffset(contentOffset, animated: animated) }
    }
    /// Whether a write of the offset is a person's scroll's: UIKit's, through a drag and the coast after it.
    private var holdsHiddenAxes: Bool { Self.offsetWrites == 0 && personIsScrolling }
    /// UIKit keeps `isDragging` through the coast after a drag.
    private var personIsScrolling: Bool { isDragging || isDecelerating }
    /// Whether an animation of the offset to `offset` would stall. UIKit writes an animation's frames after
    /// `writingOffset` returns, and during a person's scroll the hold keeps them off an axis the style hides: such a
    /// scroll lands at once, as a list's does under a dragging finger (`CollectionHost`).
    func wouldHoldAnimation(to offset: CGPoint) -> Bool {
        personIsScrolling && ((!scrollsX && !PixelGrid.same(offset.x, contentOffset.x, in: self))
            || (!scrollsY && !PixelGrid.same(offset.y, contentOffset.y, in: self)))
    }
    /// The rest and velocity Exact reports for a lift (`scrolldragend`): UIKit's `target`, but on an axis the style
    /// hides the offset it has and no velocity.
    package func reportedDragEnd(_ target: CGPoint, velocity: CGPoint) -> (rest: CGPoint, velocity: CGPoint) {
        #if DEBUG
        assertKernelRangeOnHiddenAxes()
        #endif
        var rest = target, velocity = velocity
        if !scrollsX { velocity.x = 0; rest.x = contentOffset.x }
        if !scrollsY { velocity.y = 0; rest.y = contentOffset.y }
        return (rest, velocity)
    }
    #if os(tvOS)
    /// The offset the remote's last step scrolls to, and when it began
    /// (`RemoteTVOS.swift`): a step pressed during that animation goes on
    /// from there.
    var remoteStepTarget: (offset: CGPoint, at: CFTimeInterval)?
    #endif
    /// Let native body buttons (LLP 1069.011 D4) and tap-only invoker overlays
    /// yield to scrolling; UIKit normally keeps a UIControl's touch. Input-owning
    /// surfaces and other controls keep their existing rules.
    package override func touchesShouldCancel(in view: UIView) -> Bool {
        guard !CanvasInputs.owns(view) else { return false }
        if view is NativeButtonIOS { return true }
        if let button = view as? InvokerButton, !button.showsMenuAsPrimaryAction { return true }
        return super.touchesShouldCancel(in: view)
    }
    package override func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
        if gesture === panGestureRecognizer {
            let velocity = panGestureRecognizer.velocity(in: self)
            let location = panGestureRecognizer.location(in: self)
            let translation = panGestureRecognizer.translation(in: self)
            if !admitsPan(velocity: velocity, translation: translation, start: CGPoint(x: location.x - translation.x, y: location.y - translation.y)) { return false }
        }
        #if os(iOS)
        if gesture === pinchGestureRecognizer, !admitsPinch(at: gesture.location(in: self)) { return false }
        #endif
        return super.gestureRecognizerShouldBegin(gesture)
    }
    /// The pan's own check, apart from UIKit's: along an axis the style
    /// scrolls (UIKit begins none along an axis with no range, and a hidden
    /// one keeps its range for scripts), `touch-action` intersected
    /// from the node hit at `start` through this container, then chaining.
    /// The direction is the velocity, or the movement that crossed the slop
    /// while UIKit has none yet, as a photo's yield reads it (LLP 1057.001
    /// rule 2), so the drag it steps aside from is taken here.
    package func admitsPan(velocity: CGPoint, translation: CGPoint, start: CGPoint, chain: Bool = true) -> Bool {
        let direction = velocity == .zero ? translation : velocity
        if direction != .zero, !(abs(direction.x) > abs(direction.y) ? scrollsX : scrollsY) { return false }
        let hit = hitTest(start, with: nil)
        if CanvasInputs.owns(hit) { return false }
        // Touch-action governs a pan's initial direction, not its reversal.
        if !(hit ?? self).touchActionAllowsPan(direction, through: { $0 === self }) { return false }
        return !chain || !handsOff(direction)
    }
    #if os(iOS)
    /// A zoomable scroller's pinch (LLP 1057.001.000 §3): rule 2, where
    /// `touch-action` from the node under the fingers through this container
    /// allows `pinch-zoom`, and never over a surface that owns its input.
    func admitsPinch(at point: CGPoint) -> Bool {
        var view = hitTest(point, with: nil)
        if CanvasInputs.owns(view) { return false }
        while let current = view {
            if let node = current as? NodeView, !node.allowsTouchPinch { return false }
            if current === self { break }
            view = current.superview
        }
        return scrollingNode?.allowsTouchPinch ?? true
    }
    #endif
    /// CSS's scroll chaining at a gesture's start (LLP 1070 G1, Q4 as ruled
    /// provisionally): under `overscroll-behavior: auto`, a drag that begins
    /// at this view's edge and pushes outward belongs to the enclosing
    /// scroller that can take it, as Chrome and Safari chain it, instead of
    /// UIKit's rubber band here. Only for a known direction, on an axis this
    /// view actually scrolls; `contain` keeps the band, `none` keeps the
    /// gesture with no band. Never mid-gesture: UIKit asks once, at begin.
    func handsOff(_ velocity: CGPoint) -> Bool {
        guard velocity != .zero, let owner = scrollingNode else { return false }
        let horizontal = abs(velocity.x) > abs(velocity.y)
        let behavior = owner.style[horizontal ? "overscroll_behavior_x" : "overscroll_behavior_y"]?.string ?? "auto"
        // One flag for both axes, written each gesture so a style that leaves
        // `none` gets its band back: off for this drag's `none`, or for an
        // axis this view scrolls under `none`.
        let still = { (axis: String) in owner.style["overscroll_behavior_\(axis)"]?.string == "none" }
        bounces = !(behavior == "none" || (scrollsX && still("x")) || (scrollsY && still("y")))
        return passesOn(velocity)
    }
    /// `handsOff`'s answer without its side effect, for a descendant's
    /// recognizer that yields to this view's pan: whether a drag in
    /// `velocity` begun now chains to an enclosing scroller, unless the
    /// sheet this view's list resizes takes it at the edge.
    package func passesOn(_ velocity: CGPoint) -> Bool {
        #if os(iOS)
        if (scrollingNode?.heightRecognizer as? SheetScrollGesture)?.takesEdge(in: self, direction: velocity) == true { return false }
        #endif
        return chains(velocity)
    }
    /// Whether a drag in `velocity` begun now chains to an enclosing
    /// scroller by CSS's rule alone, before a sheet's claim on the edge
    /// (`passesOn`; LLP 1057.001 rule 2).
    package func chains(_ velocity: CGPoint) -> Bool {
        guard velocity != .zero, let owner = scrollingNode else { return false }
        let horizontal = abs(velocity.x) > abs(velocity.y)
        guard (owner.style[horizontal ? "overscroll_behavior_x" : "overscroll_behavior_y"]?.string ?? "auto") == "auto" else { return false }
        let i = adjustedContentInset
        let (at, low, high, scrolls) = horizontal
            ? (contentOffset.x, -i.left, contentSize.width + i.right - bounds.width, scrollsX)
            : (contentOffset.y, -i.top, contentSize.height + i.bottom - bounds.height, scrollsY)
        guard scrolls, high > low else { return false }
        // A finger moving toward +x pulls the content toward its start.
        let toward = horizontal ? velocity.x : velocity.y
        let atEdge = toward > 0 ? at <= low + 0.5 : at >= high - 0.5
        guard atEdge else { return false }
        // Only when an enclosing scroller can take that direction; with none,
        // the band here is all a finger can have.
        var up = superview
        while let current = up {
            if let outer = current as? UIScrollView, outer is ScrollView || outer is GroupedScroller {
                let o = outer.adjustedContentInset
                let (at, low, high, scrolls) = horizontal
                    ? (outer.contentOffset.x, -o.left, outer.contentSize.width + o.right - outer.bounds.width, (outer as? ScrollView)?.scrollsX ?? false)
                    : (outer.contentOffset.y, -o.top, outer.contentSize.height + o.bottom - outer.bounds.height, (outer as? ScrollView)?.scrollsY ?? outer.parentNode?.scrollsVertically ?? false)
                if scrolls && high > low && (toward > 0 ? at > low + 0.5 : at < high - 0.5) { return true }
                if scrolls, let node = (outer as? ScrollView)?.scrollingNode ?? outer.parentNode,
                   (node.style[horizontal ? "overscroll_behavior_x" : "overscroll_behavior_y"]?.string ?? "auto") != "auto" { return false }
            }
            up = current.superview
        }
        return false
    }
    /// A touch that no node took — nothing focusable, nothing pressable —
    /// ends the editing and sends the keyboard away. UIKit does nothing
    /// here by itself; hand-built iOS apps add exactly this, a tap on the
    /// background that calls `endEditing`, and that is the reason it stays
    /// (LLP 1115.000 D9.4; LLP 1008 §9 gave a page's blur as the reason).
    package override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        // An inert button can still retain focus, for example between the
        // two taps of a double-tap recognizer. Its unhandled touch is not
        // blank ground. Check before forwarding to enclosing scroll views.
        // Nor is a touch UIKit forwards from its views of a controller in this
        // scroller's content (an authored scroller that holds the navigation,
        // LLP 1115 D1): a controller's root view below the scroller, as
        // `NodeView.landing(_:)` finds one below a node.
        var target = touches.first?.view, inContent = true, hosted = false
        while let view = target {
            if let node = view as? NodeView {
                if node.presenter?.contextRetainsFocus(node) == true { return }
                break
            }
            if view === self { inContent = false }
            hosted = hosted || inContent && view.next is UIViewController
            target = view.superview
        }
        super.touchesEnded(touches, with: event)
        // A blur is the session's (LLP 1035.001 D5): wherever it is mounted,
        // never the window's — found through the nearest node above a nested
        // scroller; the viewport itself has none above it and is its own.
        if let t = touches.first, bounds.contains(t.location(in: self)) {
            var presenter = scrollingNode?.presenter ?? (self as? Viewport)?.documentNode?.presenter
            var above = superview
            while presenter == nil, let current = above {
                if let node = current as? NodeView { presenter = node.presenter; break }
                above = current.superview
            }
            #if os(iOS)
            if let presenter, presenter.textSelection.hasActiveSelection,
               t.view.map({ !presenter.textSelection.owns($0) }) ?? true {
                presenter.textSelection.clear()
            }
            #endif
            if hosted { return }
            // In UIKit's search results the touch leaves their search field editing (`endEditing(pressed:)`), wherever
            // it ends: a result's touch bubbles to a route's page viewport too
            if let presenter { presenter.endEditing(pressed: t.view ?? self); return }
            endEditing(true)
        }
    }
}

#if !os(tvOS)
/// UIKit's pull-to-refresh control, below the scroller's `padding-top`
/// (@ref LLP 1010 §6.9, the one rule a padded list takes that CSS has no
/// word for: React Native's `progressViewOffset`, placed as its
/// `RCTRefreshControl` places it). The padding is in the content, so a header
/// laid over it would hide the spinner; here the control's top sits that far
/// down the scroller's port, behind the content, and the pull uncovers it
/// between the header and the first row, where it stays while the app
/// refreshes. UIKit lays the control out as the pull goes; after each
/// layout its frame moves to that place, which is a no-op once it is there.
/// With no padding, UIKit's own place.
final class PaddedRefreshControl: UIRefreshControl {
    override func layoutSubviews() {
        super.layoutSubviews()
        // On a node's own scroll, whose padding is in its content. A grouped
        // list's collection view holds the padding as an inset: UIKit's place.
        guard superview is ScrollView, let owner = superview?.parentNode else { return }
        let top = owner.padding("top")
        guard top != 0 else { return }
        let gap = convert(CGPoint(x: 0, y: top), from: owner).y
        if gap != 0 { frame = frame.offsetBy(dx: 0, dy: gap) }
    }
}
#endif

extension Presenter {
    func finishScrollPositions(restoring: Bool, emptyBatch: Bool = false) {
        let ids = restoring ? scrollers.union(pendingScrolls) : pendingScrolls
        if restoring {
            // What the batch's `scrollIntoView`s will move, and the scrollers it writes `scrollTop` to.
            let names = Set(session?.pendingElementScrolls ?? [])
            let authored = (names.isEmpty ? [] : views.values.filter { $0.props["id"].map(names.contains) == true })
                + ids.compactMap { views[$0] }.filter { $0.pendingScrollTop != nil || $0.pendingScrollLeft != nil }
            for id in ids {
                guard let node = views[id] else { continue }
                // Navigation can resize a native port after its row projection.
                // Settle that layout only when this grouped list has a restore or authored scroll to apply.
                let needsLayout = node.props["scrollFollowEnd"] == "true" || !node.readingAnchors.isEmpty
                    || node.pendingScrollTop != nil || node.pendingScrollLeft != nil || node.hiddenScroll != nil
                if node.groupedOwner, needsLayout { node.scrollView?.layoutIfNeeded() }
                if !collections.owns(node.id) { node.restoreScrollPosition(authored: authored.contains { $0.isDescendant(of: node) }) }
            }
        }
        for id in ids { views[id]?.settleZoomIfNeeded(emptyBatch: emptyBatch) }
        for id in materialNodes {
            guard let node = views[id] else { continue }
            if let material = node.materialView {
                node.sendSubviewToBack(node.glassSlot ?? material)
                if node.textBoxLayer == nil, let ink = node.textRasterLayer, ink.superlayer === node.layer { node.insertBoxSublayer(ink) }
            }
        }
        // Every capture is restored before any authored offset lands: a
        // list's scroll outside its mounted rows reports at once, and the
        // batch its feedback applies captures, restores and clears every
        // scroller's capture, which a follow-end scroller still waiting here
        // would read as having been at its end.
        writePendingScrolls(ids, laidOut: restoring)
    }

    /// Write the positions Exact carried across a change of its own outside a batch (`retainScrollPosition`) to
    /// scrollers laid out. No batch's `restoreScrollPositions` need follow when the covers change nothing, and one
    /// that came later would write a position over the reader's scroll made meanwhile by any means, VoiceOver's or
    /// the keyboard's among them.
    package func writeCarriedScrolls() {
        let carried = pendingScrolls.filter { views[$0].map { $0.extras?.pendingScrollTransfer == true && $0.hasLayoutBox } ?? false }
        guard !carried.isEmpty else { return }
        for id in carried where views[id]?.groupedOwner == true { views[id]?.scrollView?.layoutIfNeeded() }
        writePendingScrolls(carried, laidOut: true)
    }

    /// Write `ids`' pending positions, laying a native list out first unless the caller has (`laidOut`). A position
    /// Exact carries waits while covers are still to be answered (`coversAnswerOwed`), checked before each write,
    /// since a layout or an earlier write can report them; it lands in the layout their answer brings.
    private func writePendingScrolls(_ ids: Set<UInt32>, laidOut: Bool) {
        for id in ids {
            guard let node = views[id] else { continue }
            if !laidOut, node.groupedOwner { node.scrollView?.layoutIfNeeded() }
            guard node.extras?.pendingScrollTransfer != true || !navigation.coversAnswerOwed else { continue }
            if node.pendingScrollTop != nil || node.pendingScrollLeft != nil { collections.userIntent(node.id) }
            node.applyPendingScroll()
        }
        pendingScrolls = pendingScrolls.filter { views[$0]?.pendingScrollTop != nil || views[$0]?.pendingScrollLeft != nil }
    }
}

extension NodeView {
    /// A capability supplies the only physical scroller for this node;
    /// its delegate still owns cells and forwards the shared callbacks.
    package func mountNativeScrollView(_ view: UIScrollView?, contentInsets: UIEdgeInsets = .zero) {
        if extras?.nativeScrollView !== view {
            afterScrollAnimation = nil
            authoredScrollAnimating = false
            if let previous = extras?.nativeScrollView {
                retainScrollPosition(from: previous)
                KeyboardDrag.bind(previous, to: nil) // the replaced backend is no longer the node's
                ScrollInsetsIOS.release(previous) // its insets and policies back as the writer found them (LLP 1123 D14)
            }
        }
        if view != nil || extras?.nativeScrollView != nil {
            more.nativeScrollContentInsets = view == nil ? .zero : contentInsets
        }
        guard extras?.nativeScrollView !== view else { return }
        let ownedEdge = presenter?.registersEdge(self) == true
        presenter?.pinnedRoom.forget(scrollView, node: self)
        resetScrollSnap()
        if reach != .zero || reachGiven { forgetReach() } // its reach goes, which its successor takes anew (LLP 1123 D13)
        more.nativeScrollView = view
        more.nativeScrollSnap = view.map { _ in ScrollSnap.State() }
        more.nativeScrollDelegate = view?.delegate
        if scrollView == nil { presenter?.scrollers.remove(id) }
        else { presenter?.scrollers.insert(id) }
        scrollWritten = nil
        view?.contentInsetAdjustmentBehavior = .never
        // Placed by its box and its reach as one value (`scrollFrame`; LLP 1123, the insets model's "Frames"), never by
        // its box alone
        view?.autoresizingMask = []
        syncScroll()
        updateRefresh()
        applyAffordances()
        presenter?.scrollBackendChanged(self, registeredEdge: ownedEdge)
        #if os(iOS)
        writeKeptTerms() // the backend set up, native or the plain one the node falls back to
        #endif
    }

    /// The reader's move supersedes a position Exact carries (`retainScrollPosition`), as an authored write does.
    package func dropCarriedScroll() {
        if extras?.pendingScrollTransfer == true { pendingScrollTop = nil; pendingScrollLeft = nil }
    }

    /// `sv`'s adjusted inset moved: while `sv` is this node's scroll view and the node an arranged pane joined to UIKit's
    /// adjustment, the arrangement takes a pass, which publishes its owners' values and the route's covers anew.
    package func scrollInsetMoved(_ sv: UIScrollView) {
        #if os(iOS)
        if #available(iOS 27.1, *), scrollView === sv { presenter?.arrangements.scrollInsetMoved(id) }
        #endif
        // Workaround (`SmoothScrollRetargetIOS.swift`): shift a running smooth `scrollTop`/`scrollLeft` animation when insets change.
        SmoothScrollRetarget.insetsChanged(on: sv)
    }

    /// Whether a scroll newer than a position Exact carries is under way on `sv`: one the scroll view makes itself
    /// (`scrollsItself`), an element reveal, or a list's smooth correction
    package func scrollUnderWay(_ sv: UIScrollView) -> Bool {
        sv.scrollsItself || presenter?.elementScrolls.revealing(sv) != nil || presenter?.collections.animating.contains(id) == true
    }

    /// A replacement keeps the logical offset; an authored write takes priority. A position saved while the scroller had
    /// no port (`hiddenScroll`) is already the reader's, and `applyPendingScroll` restores it into whichever scroll view
    /// the node has then: nothing is carried over it.
    package func retainScrollPosition(from view: UIScrollView) {
        guard hiddenScroll == nil else { return }
        let authored = extras?.pendingScrollTransfer != true && (pendingScrollTop != nil || pendingScrollLeft != nil)
        if pendingScrollTop == nil { pendingScrollTop = Double(view.contentOffset.y + scrollTopInset(view)) }
        if pendingScrollLeft == nil { pendingScrollLeft = Double(view.contentOffset.x + scrollLeftInset(view)) }
        more.pendingScrollTransfer = !authored
        presenter?.pendingScrolls.insert(id)
    }

    /// UIKit owns a native list's row geometry, including rows offscreen.
    private func scrollRect(_ node: NodeView, in sv: UIScrollView) -> CGRect? {
        if groupedOwner { return presenter?.groupedLists?.projectedRect(for: node, in: sv) }
        return node.isDescendant(of: sv) && !node.isHidden ? node.convert(node.bounds, to: sv) : nil
    }

    func captureScrollPosition(focused: NodeView?) {
        // UIKit may have pending row geometry and its own offset adjustment.
        // Snapshot both from the same layout only when anchors or follow-end state will be captured.
        if groupedOwner, let sv = scrollView,
           props["scrollFollowEnd"] == "true" || sv.contentOffset.y + sv.adjustedContentInset.top > 0.5 {
            sv.layoutIfNeeded()
        }
        beforeLayoutScroll = scrollView.map { ($0.contentOffset, scrollTopInset($0), scrollLeftInset($0), extras?.nativeScrollContentInsets.top ?? 0) }
        followedScroll = nil
        readingAnchors.removeAll(keepingCapacity: true)
        scrollAnchor = nil
        let suppressAnchoring = presenter?.owners.suppressesScrollAnchoring(for: self) == true
        guard props["scrollFollowEnd"] == "true", let sv = scrollView else {
            activeReadingAnchor = nil; anchoredScrollTop = nil; retainedScrollTop = nil
            if !suppressAnchoring, let sv = scrollView {
                if groupedOwner {
                    // UIKit quantizes offsets independently of fractional insets.
                    // A rounding difference at the start is not a reading anchor.
                    if sv.contentOffset.y + sv.adjustedContentInset.top > 0.5 { readingAnchors = presenter?.groupedLists?.scrollAnchors(for: id) ?? [] }
                } else { captureScrollAnchor(sv, focused: focused) }
            }
            return
        }
        let maximum = max(-sv.adjustedContentInset.top, sv.contentSize.height + sv.adjustedContentInset.bottom - sv.bounds.height)
        // A retained route can gain height when another route hides the keyboard.
        // That clamp is not the reader choosing the end. Keep its intended offset
        // until the returning viewport can fit it, or the reader scrolls again.
        // (the anchor a value this host set, the offset UIKit's read-back of it: PixelGrid.same)
        if !(anchoredScrollTop.map { PixelGrid.same($0, sv.contentOffset.y, in: sv) } ?? false) { retainedScrollTop = nil }
        // An animated follow of the end (below) is still the end, mid-flight.
        let capturedTop = retainedScrollTop ?? sv.contentOffset.y
        followedScroll = (capturedTop,
                          (retainedScrollTop == nil && sv.contentOffset.y >= maximum - 1) || followingEndAnimated,
                          abs(capturedTop + sv.adjustedContentInset.top) <= 0.5,
                          scrollPortInsets(sv).top)
        guard !suppressAnchoring, let followedScroll, !followedScroll.end, followedScroll.top + sv.adjustedContentInset.top > 0.5 else { return }
        // A scroll by the reader invalidates the prior choice. Anchoring's
        // own adjustment does not: keep the same surviving row across batches.
        if anchoredScrollTop.map({ PixelGrid.same($0, sv.contentOffset.y, in: sv) }) == true, let node = activeReadingAnchor,
           presenter?.views[node.id] === node, scrollRect(node, in: sv) != nil, !node.isHidden {
            let rect = scrollRect(node, in: sv) ?? .zero
            if rect.width > 0, rect.height > 0, rect.intersects(sv.bounds) { readingAnchors.append((node, rect.minY)) }
        }
        // Prefer the first fully visible box; descend into a partially visible
        // one. This keeps a message stable when rows above it change height.
        // Coordinates are in the scroll view's content space, not the window.
        func anchors(in view: UIView) {
            for case let node as NodeView in view.subviews where !node.isHidden {
                let rect = node.convert(node.bounds, to: sv)
                guard rect.width > 0, rect.height > 0, rect.intersects(sv.bounds) else { continue }
                if !sv.bounds.contains(rect) { anchors(in: node.container) }
                readingAnchors.append((node, rect.minY))
            }
        }
        // Keep later visible candidates too: a deleted anchor cannot hold the
        // reader's position, but the next surviving message still can.
        if groupedOwner { readingAnchors = presenter?.groupedLists?.scrollAnchors(for: id) ?? [] }
        else { anchors(in: (sv as? ScrollView)?.content ?? sv) } // its children are in its content view (`ScrollContent`)
    }
    /// `authored`: the batch asks for a scroll of it (a `scrollIntoView` of
    /// something in it, which comes after the batch), which wins over the end-follow.
    func restoreScrollPosition(authored: Bool = false) {
        defer { followedScroll = nil; readingAnchors.removeAll(keepingCapacity: true); scrollAnchor = nil }
        guard props["scrollFollowEnd"] == "true", let sv = scrollView else {
            if let sv = scrollView {
                if groupedOwner, let anchor = readingAnchors.first(where: { presenter?.views[$0.node.id] === $0.node && scrollRect($0.node, in: sv) != nil }),
                   let rect = scrollRect(anchor.node, in: sv) {
                    #if DEBUG
                    assert(presenter?.owners.suppressesScrollAnchoring(for: self) != true,
                           "readingAnchors must not shift contentOffset during a band-only owner update")
                    #endif
                    let shift = rect.minY - anchor.y
                    // An element reveal heads for where its target now is instead (`IntoView.swift`).
                    if presenter?.elementScrolls.revealing(sv) != nil {
                        presenter?.elementScrolls.retarget(sv)
                    } else if authoredScrollAnimating {
                        // A smooth `scrollTop` write runs on to its target without anchoring shifting it away.
                    } else if sv.scrollsItself {
                        // Shift directly only when content above the reading anchor moved so UIKit momentum or animation is not cancelled by `setContentOffset(_:animated:false)`
                        if abs(shift) > 0.001 {
                            let y = (beforeLayoutScroll?.offset.y ?? sv.contentOffset.y) + shift
                            if !PixelGrid.same(sv.contentOffset.y, y, in: sv) {
                                ScrollView.writingOffset { sv.contentOffset = CGPoint(x: sv.contentOffset.x, y: y) }
                            }
                        }
                    } else {
                        let i = sv.adjustedContentInset
                        // Native layout may already have moved the offset. Restore the captured reading position, counting the
                        // row shift once, and at rest keep CSS `scrollTop` across a change of the port's start inset, as UIKit
                        // keeps a grouped collection's row in its port when a large title turns inline (LLP 1123 D14, "Inset
                        // adoption"); the list's own padding is content, across which the row stays put
                        let port = { (inset: CGFloat, room: CGFloat) in inset - room }
                        let moved = authoredScrollAnimating ? 0
                            : beforeLayoutScroll.map { port($0.topInset, $0.room) - port(scrollTopInset(sv), extras?.nativeScrollContentInsets.top ?? 0) } ?? 0
                        let top = (beforeLayoutScroll?.offset.y ?? sv.contentOffset.y) + moved + shift
                        let y = min(max(top, -i.top), max(-i.top, sv.contentSize.height + i.bottom - sv.bounds.height))
                        let target = PixelGrid.offset(CGPoint(x: sv.contentOffset.x, y: y), in: sv)
                        if !PixelGrid.same(sv.contentOffset, target, in: sv) { sv.setContentOffset(target, animated: false) }
                    }
                } else if !groupedOwner { restoreScrollAnchor(sv) }
            }
            return
        }
        let minimum = -sv.adjustedContentInset.top
        let maximum = max(minimum, sv.contentSize.height + sv.adjustedContentInset.bottom - sv.bounds.height)
        // The app's scroll owns the offset until it settles: the end is not
        // followed meanwhile, `scrollFollowEnd` turning true included (no
        // capture: the port stays where it is), and once it settles only
        // where it rests at the end (LLP 1070.000 §15).
        let owned = authored || authorOwnsScroll(sv)
        let port = scrollPortInsets(sv).top
        let prior = followedScroll ?? (owned ? (top: sv.contentOffset.y, end: false, start: false, port: port) : (top: maximum, end: true, start: false, port: port))
        let follows = prior.end && !owned
        // At rest at the start, UIKit's new minimum follows an inset change.
        // A captured physical offset would replay the obsolete inset instead.
        let userMoving = sv.isTracking || sv.isDragging || sv.isDecelerating
        let restingStart = groupedOwner && prior.start && !sv.scrollsItself
        var top = restingStart ? minimum : prior.top
        activeReadingAnchor = nil
        if !prior.end, let anchor = readingAnchors.first(where: {
            presenter?.views[$0.node.id] === $0.node && scrollRect($0.node, in: sv) != nil
        }) {
            #if DEBUG
            assert(presenter?.owners.suppressesScrollAnchoring(for: self) != true,
                   "scrollFollowEnd readingAnchors must not shift contentOffset during a band-only owner update")
            #endif
            activeReadingAnchor = anchor.node
            top += (scrollRect(anchor.node, in: sv)?.minY ?? anchor.y) - anchor.y
        }
        // At rest mid-list, CSS `scrollTop` is kept across a change of the port's start inset, as UIKit keeps it (LLP 1123
        // D14): not at the end it was at, which D14 puts first, nor while the scroller moves, by the reader or by an
        // animation UIKit or a smooth write runs, which keep the offset as they find it
        let moving = sv.scrollsItself && !followingEndAnimated
        let kept = restingStart || prior.end || sv.scrollsItself || authoredScrollAnimating ? top : top + prior.port - port
        let y = Self.followedTop(current: sv.contentOffset.y, minimum: minimum, maximum: maximum, end: follows, top: kept,
                                 moving: userMoving)
        let inactive = window == nil || presenter?.navigation.isInactiveRoute(containing: self, layout: true) == true
        retainedScrollTop = !prior.end && kept > maximum && (inactive || retainedScrollTop != nil) ? kept : nil
        if presenter?.elementScrolls.revealing(sv) != nil {
            // An element reveal heads for where its target now is instead (`IntoView.swift`).
            presenter?.elementScrolls.retarget(sv)
        } else if authoredScrollAnimating {
            // A smooth `scrollTop` write runs on to its target, as UIKit's own animation does.
        } else if moving {
            // Defer end-follow until user interaction ends and shift directly for real anchor moves so `setContentOffset` never cancels pan, momentum, rubber band, or scroll-to-top
            if userMoving && follows {
                followsEndAfterInteraction = true
            } else if !follows, abs(top - prior.top) > 0.001 {
                let nextY = groupedOwner ? top : sv.contentOffset.y + top - prior.top
                if !PixelGrid.same(sv.contentOffset.y, nextY, in: sv) {
                    ScrollView.writingOffset { sv.contentOffset = CGPoint(x: sv.contentOffset.x, y: nextY) }
                }
            }
        } else {
            let target = PixelGrid.offset(CGPoint(x: sv.contentOffset.x, y: y), in: sv)
            if !PixelGrid.same(sv.contentOffset, target, in: sv) {
                // `scroll-behavior: smooth`: an end that moved down (a message
                // appended) is followed with UIKit's scroll animation, as a
                // smooth `scrollTop` write is; a shrink or a jump up lands at once.
                let animate = follows && y > sv.contentOffset.y && style["scroll_behavior"]?.string == "smooth" && !ExactEnv.agentFreezes && window != nil
                followingEndAnimated = animate
                sv.setContentOffset(target, animated: animate)
            }
        }
        // UIKit quantizes the assigned offset. Compare its actual stored value
        // next time so that rounding cannot masquerade as a reader's scroll.
        anchoredScrollTop = sv.contentOffset.y
    }


    /// Whether `fitScroll`, or a list's `CollectionHost.fit`, holds back a
    /// new content size `size`: while a scroll to the top (`scrollsToTop`)
    /// has the offset above the scroller's top, as it has under a collapsed
    /// large title on its way to the open title's inset
    /// (`NavigationHost.scrollToTop`, the status bar's tap). UIKit puts an
    /// offset there back at the top when the content size changes, and the
    /// title stops partly open, as when a `cqh` length (LLP 1123 D12) resizes
    /// the content while the title opens. A size held waits for the offset to
    /// come back in range, or for a drag (`releaseSize`), even once the scroll
    /// to the top has ended.
    package func holdsSize(_ sv: UIScrollView, for size: CGSize) -> Bool {
        let held = size != sv.contentSize && (toTopBegan != nil || heldSize != nil) && sv.contentOffset.y < -sv.adjustedContentInset.top - 0.5 && !sv.isTracking
        heldSize = held ? size : nil
        return held
    }

    /// Places `sv` at `frame`. A new size can leave the offset past the range it has with the content size it had,
    /// and UIKit clamps it at once, to a range no layout gives: a batch is one layout, so `fitScroll` puts the CSS
    /// `scrollLeft` kept here back once the content stands. A list `collections` owns is left out and keeps what
    /// UIKit leaves.
    func placeScrollFrame(_ sv: UIScrollView, _ frame: CGRect) {
        let frame = movePortFirst(sv) ? scrollFrame : frame
        guard sv.frame != frame else { return }
        if sv.frame.size != frame.size, sv === scroll, presenter?.collections.owns(id) != true, presenter?.leftBeforeFrame[id] == nil {
            presenter?.leftBeforeFrame[id] = sv.contentOffset.x + scrollLeftInset(sv)
        }
        sv.frame = frame
    }

    /// The scroll container's content size: the kernel's extent on both axes,
    /// never less than the box or, down an axis that scrolls, the port UIKit's
    /// insets leave (`scrollFloor`). An axis the style hides keeps its extent
    /// for a script to scroll (CSS `overflow: hidden`); a person's scroll
    /// leaves it (`ScrollView.admitsPan`), and content that fits it gives UIKit
    /// no range there (`scrollContentWidth(for:)`).
    package func fitScroll() {
        presenter?.scrollFitOwed.remove(id)
        guard let sv = scroll else { return }
        let s = presenter?.gridScale ?? 1, box = scrollFloorWidth(sv)
        let shift = CGPoint(x: contentFit(sv, vertical: false).shift, y: contentFit(sv, vertical: true).shift)
        let size = CGSize(width: scrollContentWidth(for: sv), height: scrollContentHeight(for: sv))
        applyContentSize(sv, size: size, shift: shift)
        // Puts back the CSS `scrollLeft` UIKit clamped as `placeScrollFrame` placed the frame before this content, as
        // far as the range allows, unless the reader or an animation moves the sideways axis
        if let left = presenter?.leftBeforeFrame.removeValue(forKey: id), !sv.activeScrollAxes(under: sv.adjustedContentInset).x {
            let i = sv.adjustedContentInset, high = max(-i.left, sv.contentSize.width + i.right - sv.bounds.width)
            let x = PixelGrid.clamp(left - scrollLeftInset(sv), -i.left, high, scale: s)
            if abs(x - sv.contentOffset.x) > 0.01 { ScrollView.writingOffset { sv.contentOffset.x = x } }
        }
        // Forced bounce on a carousel's computed y traps Mac wheel input; one travels a quarter of its width or lays a
        // row (itself, or a child wider than the port), and a page a few points too wide keeps its bounce.
        let floorW = sv.crossAxisX ? sv.bounds.width : box
        let travel = sv.scrollsX ? size.width - floorW : 0
        let row = { (v: NodeView) in v.style["display"]?.string == "flex" || v.style["flex_direction"] != nil ? !(v.style["flex_direction"]?.string ?? "row").hasPrefix("column") : false }
        let carousel = travel > 0.5 && (travel > box / 4 || row(self) || container.subviews.contains { ($0 as? NodeView).map { $0.frame.width > box + 0.5 && row($0) } ?? false })
        // One that fits inside an author's scroller that scrolls down leaves
        // the drag to it, as a nested UIScrollView does (an `EmptyState` in a
        // page's `scroll`). The presenter's viewport is no author's.
        let fits = size.height <= sv.bounds.height + 0.5
        // Pull to refresh needs its own drag.
        var nested = false, up = fits && !handlers.contains("refresh") ? sv.superview : nil
        while let v = up, !nested {
            if let outer = v as? ScrollView, !(outer is Viewport) { nested = outer.scrollsY }
            up = v.superview
        }
        sv.alwaysBounceVertical = sv.scrollsY && !nested && (!fits || !carousel)
        // A row that scrolls only sideways bounces sideways whatever its content's width, as SwiftUI's horizontal scroll
        // view does: a short shelf of cards still gives under a swipe
        if !sv.scrollsX { sv.alwaysBounceHorizontal = false }
        else if !sv.scrollsY { sv.alwaysBounceHorizontal = true }
    }

    /// Applies `size` and reversed-axis `contentShift`, keeping the CSS scroll position across shift changes
    /// so initial mount opens at CSS 0 (bottom for `column-reverse`) and resizes/growth do not jump.
    func applyContentSize(_ sv: ScrollView, size: CGSize, shift newShift: CGPoint) {
        let oldShift = sv.contentShift
        let resize = !holdsSize(sv, for: size) && sv.contentSize != size
        guard resize || newShift != oldShift else { return }
        SafeAreaSteps.stepping {
            let before = sv.contentOffset
            let moving = sv.scrollsItself
            if resize { sv.contentSize = size }
            guard newShift != oldShift else { return }
            sv.contentShift = newShift
            let target: CGPoint
            if !moving, presenter?.applying == true, let saved = beforeLayoutScroll {
                target = CGPoint(x: saved.offset.x + saved.leftInset - scrollLeftInset(sv),
                                 y: saved.offset.y + saved.topInset - scrollTopInset(sv))
            } else {
                target = CGPoint(x: before.x + newShift.x - oldShift.x, y: before.y + newShift.y - oldShift.y)
            }
            var next = moving ? target : PixelGrid.offset(target, in: sv)
            // An axis the style hides has no rubber-band travel to keep, and the person's scroll would hold it out of range
            if moving && (!sv.scrollsX || !sv.scrollsY) {
                let clamped = PixelGrid.offset(target, in: sv)
                if !sv.scrollsX { next.x = clamped.x }
                if !sv.scrollsY { next.y = clamped.y }
            }
            if !PixelGrid.same(sv.contentOffset, next, in: sv) { ScrollView.writingOffset { sv.contentOffset = next } }
        }
    }

    /// The size held back (`holdsSize`) is set once nothing holds it, and at
    /// once as a drag begins (`dragging`), when the offset is the finger's.
    func releaseSize(dragging: Bool = false) {
        guard let size = heldSize, let sv = scroll else { return }
        if dragging { heldSize = nil } else if holdsSize(sv, for: size) { return }
        if sv.contentSize != size { sv.contentSize = size }
    }

    /// A scroll to the top begins on the scroller (`holdsSize`). It ends with
    /// its animation (`scrollViewDidEndScrollingAnimation` for a tab's,
    /// `scrollViewDidScrollToTop` for the status bar's) or as a drag begins,
    /// and a second after it began at the latest, should UIKit report no end;
    /// another scroll to the top meanwhile has its own second.
    package func scrollsToTop() {
        let began = CACurrentMediaTime()
        toTopBegan = began
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in if self?.toTopBegan == began { self?.endScrollToTop() } }
    }

    /// The scroll to the top is over: what it held back is set, at once as a
    /// drag begins, else once the offset is back in range.
    func endScrollToTop(dragging: Bool = false) {
        toTopBegan = nil
        releaseSize(dragging: dragging)
        finishPendingSnap()
    }

    /// `instant`: a page that arrived (LLP 1153 D5.1), which `scroll-behavior: smooth` does not animate.
    func applyPendingScroll(instant: Bool = false) {
        // Hold a saved position, and a position written meanwhile, until the port has a size. A pane UIKit shows again,
        // or one UIKit hid when its arrangement ends, stays covered whole, laid out as `display: none`, until the covers
        // that follow are delivered, and a write before then would clamp to the top.
        if hiddenScroll != nil, let sv = scrollView, sv.bounds.isEmpty, hasLayoutBox { return }
        defer { pendingScrollTop = nil; pendingScrollLeft = nil }
        guard let sv = scrollView else { return }
        // A position Exact carries (`retainScrollPosition`) gives way to a scroll under way, before anything here stops it
        if extras?.pendingScrollTransfer == true, scrollUnderWay(sv) { return }
        // An authored position takes over from a smooth correction.
        if (pendingScrollTop != nil || pendingScrollLeft != nil), presenter?.collections.animating.contains(id) == true {
            presenter?.collections.stopAnimation(id)
        }
        // It replaces an element reveal, as on the Mac (LLP 1070.000 §14).
        if pendingScrollTop != nil || pendingScrollLeft != nil { presenter?.elementScrolls.cutReveal(sv) }
        if pendingScrollTop != nil { retainedScrollTop = nil }
        guard hasLayoutBox else {
            if hiddenScroll == nil {
                hiddenScroll = beforeLayoutScroll.map { CGPoint(x: $0.offset.x + $0.leftInset, y: $0.offset.y + $0.topInset) } ?? .zero
            }
            return
        }
        if let saved = hiddenScroll {
            hiddenScroll = nil
            writeScrollPosition(in: sv, left: Double(saved.x), top: Double(saved.y), animated: false)
            // Keep the restored position over one carried from another scroll view (a replaced backend, the title's
            // new scroller), which is that view's, not the reader's
            if extras?.pendingScrollTransfer == true { return }
        }
        guard pendingScrollTop != nil || pendingScrollLeft != nil else { return }
        // `scroll-behavior: smooth` (CSS) animates a prop write, never a
        // reader's own scroll. Under the agent's frozen clock it lands at once
        // (as a modal presents, LLP 1035.003 D5), so `layout` reads the target.
        let smooth = !instant && extras?.pendingScrollTransfer != true && style["scroll_behavior"]?.string == "smooth"
            && !ExactEnv.agentFreezes && !DisplayPreferences.reducedMotion
        let (left, top) = snapAuthoredScroll(in: sv, left: pendingScrollLeft, top: pendingScrollTop, authored: extras?.pendingScrollTransfer != true)
        writeScrollPosition(in: sv, left: left, top: top, animated: smooth)
    }

    /// Scroller whose UIKit scroll animation is being replaced or stopped by `writeScrollPosition`,
    /// so UIKit's synchronous `scrollViewDidEndScrollingAnimation(_:)` does not drop authored state or fire `scrollend` early.
    nonisolated(unsafe) static weak var cuttingScrollAnimation: UIScrollView?

    /// Convert a logical write only after native layout, clamped to the
    /// range UIKit has. The write can change that range: it can collapse a
    /// large title or hide a search field, which narrows the inset and moves
    /// the content's end. Once the bar is laid out for the new offset the
    /// same intent is applied again, at once for an instant write and when
    /// UIKit's animation lands for a smooth one, so a write to the end ends
    /// where the content does under the bar as it is then.
    private func writeScrollPosition(in sv: UIScrollView, left: Double?, top: Double?, animated wantsAnimation: Bool) {
        let initial = scrollTarget(in: sv, left: left, top: top)
        let wasAnimating = authoredScrollAnimating || afterScrollAnimation != nil || followingEndAnimated
            || { if #available(iOS 17.4, tvOS 17.4, *) { return sv.isScrollAnimating } else { return false } }()
        guard !PixelGrid.same(sv.contentOffset, initial, in: sv) else {
            if wasAnimating {
                authoredScrollAnimating = false
                followingEndAnimated = false
                afterScrollAnimation = nil
                do {
                    let previous = Self.cuttingScrollAnimation
                    Self.cuttingScrollAnimation = sv
                    defer { Self.cuttingScrollAnimation = previous }
                    ScrollView.writingOffset { sv.setContentOffset(sv.contentOffset, animated: false) }
                }
                endScrollToTop()
                scrollMayHaveEnded(sv)
            }
            return
        }
        let inset = sv.adjustedContentInset.top
        let userHolding = (sv.isTracking && sv.isDragging) || sv.isZooming || sv.isZoomBouncing
        let animated = wantsAnimation && sv.window != nil && !userHolding
            && (sv as? ScrollView)?.wouldHoldAnimation(to: initial) != true
        authoredScrollAnimating = animated
        followingEndAnimated = false
        afterScrollAnimation = nil
        do {
            let previous = Self.cuttingScrollAnimation
            Self.cuttingScrollAnimation = sv
            defer { Self.cuttingScrollAnimation = previous }
            ScrollView.writingOffset {
                if animated && sv.isDecelerating {
                    if #available(iOS 17.4, tvOS 17.4, *) {
                        sv.stopScrollingAndZooming()
                    } else {
                        sv.setContentOffset(sv.contentOffset, animated: false)
                    }
                }
                sv.setContentOffset(initial, animated: animated)
            }
        }
        if animated {
            // Workaround (`SmoothScrollRetargetIOS.swift`): track in-flight inset changes for UIKit's fixed-destination animation.
            if SmoothScrollRetarget.begin(for: self, in: sv, left: left, top: top, initial: initial) { return }
            authoredScrollAnimating = false
            if wasAnimating { endScrollToTop(); scrollMayHaveEnded(sv) }
            return
        }
        // A partial large-title collapse shrinks `adjustedContentInset.top` by the first step's
        // scroll delta, so re-applying the target can finish collapsing the remaining title height;
        // iterate until the bar's inset reaches its fixed point.
        var currentInset = inset
        for _ in 0..<8 {
            Self.layOutBar(over: sv)
            sv.layoutIfNeeded()
            let now = sv.adjustedContentInset.top
            guard abs(now - currentInset) > 0.25 else { break }
            currentInset = now
            let settled = scrollTarget(in: sv, left: left, top: top)
            if PixelGrid.same(sv.contentOffset, settled, in: sv) { break }
            ScrollView.writingOffset { sv.setContentOffset(settled, animated: false) }
        }
        if wasAnimating { endScrollToTop(); scrollMayHaveEnded(sv) }
    }

    /// The offset a logical write of `left` and `top` asks of `sv`, each clamped to its range. An axis the write does
    /// not name keeps its native coordinate as it is, past its range too: a pull under a finger stays pulled.
    func scrollTarget(in sv: UIScrollView, left: Double?, top: Double?) -> CGPoint {
        let i = sv.adjustedContentInset, inset = scrollTopInset(sv)
        let y = top.map { CGFloat($0) - inset == sv.contentOffset.y ? sv.contentOffset.y : min(max(CGFloat($0) - inset, -i.top), max(-i.top, sv.contentSize.height + i.bottom - sv.bounds.height)) } ?? sv.contentOffset.y
        let leftInset = scrollLeftInset(sv)
        let x = left.map { CGFloat($0) - leftInset == sv.contentOffset.x ? sv.contentOffset.x : min(max(CGFloat($0) - leftInset, -i.left), max(-i.left, sv.contentSize.width + i.right - sv.bounds.width)) } ?? sv.contentOffset.x
        // On the pixel grid inside the range, so the content it scrolls
        // stays on it and UIKit does not clamp it off (`PixelGridIOS.swift`).
        let s = presenter?.gridScale ?? 1
        return CGPoint(x: left == nil ? x : PixelGrid.clamp(x, -i.left, max(-i.left, sv.contentSize.width + i.right - sv.bounds.width), scale: s),
                       y: top == nil ? y : PixelGrid.clamp(y, -i.top, max(-i.top, sv.contentSize.height + i.bottom - sv.bounds.height), scale: s))
    }

    /// Lays out the bar whose scroll edge `sv` is, which UIKit otherwise
    /// does at the next layout pass, where the offset can change it: a write
    /// can collapse a large title or hide a search field, which changes the
    /// scroller's inset. Only the shown bar, at rest: a covered route's waits.
    static func layOutBar(over sv: UIScrollView) {
        var at: UIResponder? = sv
        while let cur = at {
            if let c = cur as? UIViewController, c.contentScrollView(for: .top) === sv {
                guard c.navigationItem.barOpensAtTop, c.viewIfLoaded?.window != nil, let nav = c.navigationController, nav.topViewController === c,
                      nav.transitionCoordinator == nil, !nav.isNavigationBarHidden else { return }
                nav.navigationBar.setNeedsLayout()
                nav.view.setNeedsLayout()
                nav.view.layoutIfNeeded()
                return
            }
            at = cur.next
        }
    }
    /// A `refresh` handler on a scroll container is UIKit's pull-to-refresh:
    /// the control fires the event; the app's `refreshing` going false ends it.
    /// The control is on the scroller that shows (LLP 1115.000 D11.3): a
    /// grouped list's collection view, which a finger pulls, never the
    /// hidden scroll beneath it. The list asks again when its collection
    /// view comes and goes.
    package func updateRefresh() {
        // tvOS has no refresh control.
        #if !os(tvOS)
        guard let sv = scrollView else { return }
        if handlers.contains("refresh") {
            if sv.refreshControl == nil {
                let control = PaddedRefreshControl()
                control.addTarget(self, action: #selector(pulledToRefresh), for: .valueChanged)
                sv.refreshControl = control
                sv.panGestureRecognizer.addTarget(self, action: #selector(refreshPullChanged(_:)))
            }
            // One pull, one refresh: a control ended while the finger still
            // holds the list past its threshold fires again in the same pull
            // (an app that refreshes in a frame or two fired seven times in
            // one). It ends when the finger lifts (`refreshPullChanged`).
            if props["refreshing"] != "true", let control = sv.refreshControl, control.isRefreshing, !sv.isTracking {
                control.endRefreshing()
            }
        } else if sv.refreshControl != nil {
            sv.refreshControl = nil
        }
        #endif
    }
    #if !os(tvOS)
    @objc func pulledToRefresh() {
        presenter?.refresh(id)
        // An app that starts nothing leaves `refreshing` false: end promptly.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { [weak self, token = incarnation] in if self?.incarnation == token { self?.updateRefresh() } }
    }
    @objc func refreshPullChanged(_ pan: UIPanGestureRecognizer) {
        guard pan.state == .ended || pan.state == .cancelled || pan.state == .failed,
              props["refreshing"] != "true", let control = scrollView?.refreshControl, control.isRefreshing else { return }
        control.endRefreshing()
    }
    #endif
}
#endif
