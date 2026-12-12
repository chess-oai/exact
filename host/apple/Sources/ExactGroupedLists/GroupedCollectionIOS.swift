import ExactKit
#if os(iOS) || os(tvOS)
import UIKit

/// A grouped list's collection view, by type, for the agent's wheel.
final class GroupedCollectionView: UICollectionView, GroupedScroller, BandConsumer, SafeIndicators {
    /// The touch UIKit is ending, while it selects the row the touch lifted
    /// on (`didSelectItemAt`): where it lifted in the window, and the
    /// modifiers held. None for a selection from the keyboard, the remote or
    /// VoiceOver. The selection it ends takes it (`didSelectItemAt`), so a
    /// selection made from code inside that one does not inherit it.
    var lifting: (point: CGPoint, held: String)?
    #if os(iOS)
    weak var reorderList: GroupedListView?
    private var contact: GroupedReorderContact?
    private var interactive = false
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        lifting = touches.first.map { ($0.location(in: nil), KeyCodes.held(event?.modifierFlags ?? [])) }
        defer { lifting = nil }
        super.touchesEnded(touches, with: event)
    }

    func offerReorder(_ offered: Bool) {
        if offered && contact == nil {
            let contact = GroupedReorderContact()
            contact.cancelsTouchesInView = false
            contact.delaysTouchesEnded = false
            addGestureRecognizer(contact)
            self.contact = contact
        } else if !offered, let contact {
            removeGestureRecognizer(contact)
            self.contact = nil
        }
    }
    override func beginInteractiveMovementForItem(at path: IndexPath) -> Bool {
        guard reorderList?.lift(at: path) == true else { return false }
        interactive = super.beginInteractiveMovementForItem(at: path)
        if !interactive { reorderList?.movement?.cancel() }
        return interactive
    }
    override func updateInteractiveMovementTargetPosition(_ position: CGPoint) {
        if contact?.following == false { contact?.target(position) }
        if interactive { super.updateInteractiveMovementTargetPosition(position) }
    }
    override func cancelInteractiveMovement() {
        guard interactive, contact?.continueContact() != true else { return }
        abortMovement()
    }
    func abortMovement() {
        guard interactive else { return }
        interactive = false
        super.cancelInteractiveMovement()
        reorderList?.movement?.cancel()
    }
    override func endInteractiveMovement() {
        guard interactive else { return }
        interactive = false
        super.endInteractiveMovement()
        if let list = reorderList, !list.proposedMove { list.drop(in: list.source.snapshot()) }
    }
    #endif
    /// Guards re-entrant `bounds` writes caused by shrinking `super.contentSize.width` ahead of narrower bounds.
    private var shrinkingContentWidth = false
    /// A grouped list scrolls only vertically: when its width narrows (via `frame` or `bounds`) before layout updates
    /// `contentSize.width`, UIKit's automatic inset adjustment treats the horizontal axis as scrollable, turning a
    /// disappearing horizontal safe area (such as a split sidebar) into a sideways offset jump and animated bounce-back
    /// during `layoutSubviews` (`UITableView` shrinks `contentSize.width` with width here; iOS 27.1).
    private func shrinkContentWidthIfNeeded(to nextWidth: CGFloat) {
        guard !shrinkingContentWidth, nextWidth < super.bounds.width else { return }
        let width = max(0, nextWidth - max(0, super.contentInset.left) - max(0, super.contentInset.right))
        guard width < super.contentSize.width else { return }
        shrinkingContentWidth = true
        defer { shrinkingContentWidth = false }
        UIView.performWithoutAnimation { super.contentSize.width = width }
    }
    override var frame: CGRect {
        get { super.frame }
        set {
            shrinkContentWidthIfNeeded(to: newValue.width)
            super.frame = newValue
        }
    }
    /// The offset, which UIKit itself also sets (keeping the list at its
    /// start as a safe area reaches it and insets it): inside an animation
    /// UIKit has open it moves only if the last frame showed the list's node,
    /// as a `ScrollView`'s does (`Presenter.moveOrPlace`).
    override var bounds: CGRect {
        get { super.bounds }
        set {
            var newValue = newValue
            if ScrollView.suppressesFocusScroll { newValue.origin = super.bounds.origin }
            // An offset given since the layout dropped its heights, by a reader or a write, is the one kept
            if heldOffset != nil, !laying, !shrinkingContentWidth, newValue.origin != super.bounds.origin { heldOffset = newValue.origin }
            func apply() {
                shrinkContentWidthIfNeeded(to: newValue.width)
                super.bounds = newValue
            }
            guard Presenter.animationMayBeOpen, let node = owner, let presenter = node.presenter else { return apply() }
            presenter.moveOrPlace(node, apply)
        }
    }
    override func scrollRectToVisible(_ rect: CGRect, animated: Bool) {
        if !ScrollView.suppressesFocusScroll { super.scrollRectToVisible(rect, animated: animated) }
    }
    override func setContentOffset(_ contentOffset: CGPoint, animated: Bool) {
        if !ScrollView.suppressesFocusScroll { super.setContentOffset(contentOffset, animated: animated) }
    }
    /// The list's node, which the collection is the scroll view of.
    private var owner: NodeView? { superview as? NodeView }
    var writtenWhole = false
    var rewrite: (() -> Void)?
    var baseline: ScrollInsetsIOS.Baseline?
    var written: ScrollInsetsIOS.Baseline?
    var rewriteSuppressionDepth = 0
    private var rewriteOwed = false
    func clearPendingRewrite() { rewriteOwed = false }
    var hasPendingRewrite: Bool { rewriteOwed && rewrite != nil && window != nil }
    #if EXACT_INSPECT
    override var automaticallyAdjustsScrollIndicatorInsets: Bool {
        didSet { ScrollInsetsIOS.claimed(self, of: owner, "automaticallyAdjustsScrollIndicatorInsets", oldValue != automaticallyAdjustsScrollIndicatorInsets) }
    }
    override var contentInset: UIEdgeInsets { didSet { ScrollInsetsIOS.claimed(self, of: owner, "contentInset", oldValue != contentInset) } }
    override var contentInsetAdjustmentBehavior: UIScrollView.ContentInsetAdjustmentBehavior {
        didSet { ScrollInsetsIOS.claimed(self, of: owner, "contentInsetAdjustmentBehavior", oldValue != contentInsetAdjustmentBehavior) }
    }
    override var verticalScrollIndicatorInsets: UIEdgeInsets {
        didSet { ScrollInsetsIOS.claimed(self, of: owner, "verticalScrollIndicatorInsets", oldValue != verticalScrollIndicatorInsets) }
    }
    override var horizontalScrollIndicatorInsets: UIEdgeInsets {
        didSet { ScrollInsetsIOS.claimed(self, of: owner, "horizontalScrollIndicatorInsets", oldValue != horizontalScrollIndicatorInsets) }
    }
    #endif
    override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        marginsDirty = true
        // UIKit moved the band over it: D14's writer measures it anew in its layout, as a plain scroller's does.
        // Margin sync waits for layout too so transient safe-area spikes during search dismissal settle first.
        // Re-entry during terms reach settlement loses nothing: `writeTermsInsets` writes the settled terms next.
        if writtenWhole, rewrite != nil, rewriteSuppressionDepth == 0, !rewriteOwed { scheduleRewrite() }
        else if safeAreaInsets.left > 0 || safeAreaInsets.right > 0 || appliedMargins != nil { setNeedsLayout() }
    }
    func scheduleRewrite() {
        // Re-entry during terms reach settlement loses nothing: `writeTermsInsets` writes the settled terms next.
        guard writtenWhole, rewrite != nil, rewriteSuppressionDepth == 0 else { return }
        rewriteOwed = true
        setNeedsLayout()
    }
    /// An inset UIKit moves outside a layout of the list reaches the arrangement, as a plain scroller's does
    /// (`ScrollView.adjustedContentInsetDidChange`).
    override func adjustedContentInsetDidChange() {
        super.adjustedContentInsetDidChange()
        guard !NodeView.probingScroll else { return }
        owner?.scrollInsetMoved(self)
        SafeAreaSteps.react(self) { [weak self] in self?.owner?.queueScrollEvent() }
    }
    /// UIKit lays the cells out as it lays the list out, also inside an animation UIKit has open around that (a
    /// column sliding in with its route). A list no frame has shown places its cells at once, as its offset
    /// (`bounds`) and any view no frame has shown are placed (`Presenter.moveOrPlace`): animated, its self-sizing cells
    /// would grow from their estimated size down the list. A list that showed moves its cells with the animation.
    override func layoutSubviews() {
        // Re-entry during terms reach settlement loses nothing: `writeTermsInsets` writes the settled terms next.
        if rewriteOwed, rewriteSuppressionDepth == 0 {
            rewriteOwed = false
            rewrite?()
        }
        if marginsDirty { syncLayoutMargins() }
        layOut()
        // UIKit's list layout dropped the heights its cells gave and moved the offset while they were estimates
        // (`GroupedLayout`): they are given back, the list laid out with them, and the offset put back
        if let held = heldOffset {
            heldOffset = nil
            if (collectionViewLayout as? GroupedLayout)?.giveHeights() == true {
                layOut()
                let kept = scrollsItself ? held : PixelGrid.offset(held, in: self)
                if !PixelGrid.same(kept, contentOffset, in: self) { UIView.performWithoutAnimation { contentOffset = kept } }
            }
        }
        if shadowsOwed, window != nil {
            castCardShadows()
            return
        }
        var paintsShadows = hasActiveCardShadows || !insets.isEmpty
        #if os(iOS)
        // Reordering defers projection sync while card styles can still change.
        paintsShadows = paintsShadows || (contact != nil && reorderList?.movingRow != nil)
        #endif
        if paintsShadows { paintCardShadows() }
    }
    private func layOut() {
        laying = true
        defer { laying = false }
        if UIView.inheritedAnimationDuration > 0, let node = owner, let presenter = node.presenter, !presenter.showed(node) {
            UIView.performWithoutAnimation { super.layoutSubviews() }
        } else {
            super.layoutSubviews()
        }
    }
    /// The offset as it stood when UIKit's layout dropped the heights its cells gave (`GroupedLayout`), which the next
    /// layout pass gives back with them; that pass lets it go.
    private var heldOffset: CGPoint?
    /// In UIKit's own pass, whose moves of the offset are not a reader's.
    private var laying = false
    override init(frame: CGRect, collectionViewLayout layout: UICollectionViewLayout) {
        super.init(frame: frame, collectionViewLayout: layout)
        // Side clearance comes through `directionalLayoutMargins` from the controller's system minimum and D14's
        // allowance (`syncLayoutMargins`), so UIKit does not double-count `safeAreaInsets` into layout margins.
        insetsLayoutMarginsFromSafeArea = false
        // A size class sets a list section's margins, and the layout measures its rows again: in the background UIKit
        // flips it for the system's snapshots, the width unchanged (a hand-built list, iPhone Duo simulator, iOS 27.1)
        registerForTraitChanges([UITraitHorizontalSizeClass.self, UITraitVerticalSizeClass.self, UITraitLayoutDirection.self]) { (view: GroupedCollectionView, _: UITraitCollection) in
            view.marginsDirty = true
            view.heightsDropped()
        }
    }
    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    /// Called whenever UIKit drops cached heights (whole invalidation, width change, or trait
    /// change) so the list clears cached separator insets from one choke point.
    var onHeightsDropped: (() -> Void)?

    /// UIKit's layout is dropping its heights.
    func heightsDropped() {
        if heldOffset == nil { heldOffset = contentOffset }
        onHeightsDropped?()
    }
    private struct AppliedMargins: Equatable {
        var left, right: CGFloat
        var rtl: Bool
    }
    /// The side clearance D14's writer allows the list's layout (`BandConsumer.allow`), in physical left/right points.
    private var allowed: (left: CGFloat, right: CGFloat) = (0, 0)
    /// The margins last written by `syncLayoutMargins`; nil until a controller or side clearance has written them.
    private var appliedMargins: AppliedMargins?
    /// Whether `syncLayoutMargins` needs to re-read safe area, controller minimum margins, or direction on next layout.
    private var marginsDirty = true

    /// Sets the physical left and right side clearance D14's writer allows the list's layout to clear (LLP 1123 D15),
    /// written with the controller's system minimum into `directionalLayoutMargins`. UIKit then insets inset-grouped
    /// and sidebar cards, and plain/grouped row content, accessories, and separators from the band while plain and
    /// grouped row backgrounds span the collection natively.
    package func allow(left: CGFloat, right: CGFloat) {
        let next = (left: max(0, left), right: max(0, right))
        guard next != allowed else { return }
        allowed = next
        syncLayoutMargins(force: true)
    }

    /// The depth the layout clears on each side, UIKit's safe area or `allowed`, whichever is deeper, top right bottom
    /// left, which D14's writer leaves to the layout (LLP 1123 D14, D15).
    package var consumedBand: [CGFloat] {
        let safe = safeAreaInsets
        return [0, max(safe.right, allowed.right), 0, max(safe.left, allowed.left)]
    }

    /// Combines the controller's system minimum margins (when respected: `-exact-respects-system-minimum-layout-margins`)
    /// with the effective side clearance (`max(safeAreaInsets, allowed)`) into `directionalLayoutMargins`,
    /// leaving manually set margins untouched when neither a controller nor side clearance applies.
    func syncLayoutMargins(force: Bool = false) {
        guard force || marginsDirty else { return }
        marginsDirty = false
        let safe = safeAreaInsets
        let clearLeft = max(safe.left, allowed.left), clearRight = max(safe.right, allowed.right)
        let minimum = controllerMinimumMargins()
        guard minimum != nil || clearLeft > 0 || clearRight > 0 || appliedMargins != nil else { return }
        let base = minimum ?? (0, 0)
        let rtl = effectiveUserInterfaceLayoutDirection == .rightToLeft
        let next = AppliedMargins(left: base.left + clearLeft, right: base.right + clearRight, rtl: rtl)
        guard next != appliedMargins else { return }
        appliedMargins = next
        let want = NSDirectionalEdgeInsets(top: 0, leading: rtl ? next.right : next.left, bottom: 0, trailing: rtl ? next.left : next.right)
        if directionalLayoutMargins != want { directionalLayoutMargins = want }
    }

    /// The nearest layout controller's `systemMinimumLayoutMargins` in physical left/right points, or `(0, 0)` when the
    /// controller opts out of system minimums; nil when outside any controller.
    private func controllerMinimumMargins() -> (left: CGFloat, right: CGFloat)? {
        #if os(iOS)
        guard let controller = ViewPresentation.controller(for: listNode ?? self, layout: true) else { return nil }
        guard controller.viewRespectsSystemMinimumLayoutMargins else { return (0, 0) }
        let m = controller.systemMinimumLayoutMargins
        let rtl = controller.view.effectiveUserInterfaceLayoutDirection == .rightToLeft
        return (left: rtl ? m.trailing : m.leading, right: rtl ? m.leading : m.trailing)
        #else
        return nil
        #endif
    }

    /// UIKit changed the margins it gives the list's cells, or showed the
    /// list: with no batch, as when a tab first shows a list built behind
    /// it, so the kernel is told them again (`GroupedListHost.tell`).
    var marginsChanged: () -> Void = {}
    override func layoutMarginsDidChange() {
        super.layoutMarginsDidChange()
        marginsChanged()
    }
    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard window != nil else { return }
        syncLayoutMargins(force: true)
        if shadowsOwed { setNeedsLayout() }
        marginsChanged()
        scrollingNode?.writeKeptTerms() // the writer skipped it out of a window
    }

    weak var listNode: NodeView?
    var scrollingNode: NodeView? { listNode?.scrollView === self ? listNode : nil }

    /// VoiceOver's scroll is the reader's, as a drag is, and supersedes a position Exact carries (`dropCarriedScroll`)
    override func accessibilityScroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
        scrollingNode?.dropCarriedScroll()
        return super.accessibilityScroll(direction)
    }

    var card: (Int) -> NodeView? = { _ in nil }
    /// Each section's outer-shadow reach as the layout last decorated it.
    private var decorated: [Int: CGFloat] = [:]
    /// The sections' inset regions as the layout last took them (`insetsReferences`).
    private var referred: [UIContentInsetsReference?] = [nil, nil, nil]
    private var insets: [(clip: CALayer, caster: InsetShadowCaster)] = []
    private var hasActiveCardShadows = false
    /// Whether `castCardShadows()` waits for the collection's next layout in a window: the one after
    /// `owners.writeScrollers()` settles its frame, or the one it asks for as it joins a window (`didMoveToWindow()`).
    var shadowsOwed = false

    /// How far a section's card's outer shadows reach; nil when it casts none.
    private func outerReach(_ section: Int) -> CGFloat? {
        card(section)?.boxShadows.filter { !$0.inset }.map(\.reach).max()
    }

    /// Gives a shadowed card's section a background decoration that casts its
    /// outer shadows. UIKit orders a collection's views by their items'
    /// `zIndex`, so it lies above the list's own section ground and below the
    /// cells and supplementary views of every section, at whatever index
    /// reuse leaves each view.
    func decorate(_ layout: NSCollectionLayoutSection, at section: Int) {
        referred = insetsReferences
        referInsets(of: layout, referred)
        decorated[section] = outerReach(section)
        guard let reach = decorated[section] else { return }
        let item = NSCollectionLayoutDecorationItem.background(elementKind: CardShadowView.kind)
        item.zIndex = (layout.decorationItems.map(\.zIndex).max() ?? 0) + 1
        // The section's frame grown by the reach: UIKit keeps the view while
        // any of the shadow is in view, as when the card is just off screen.
        item.contentInsets = NSDirectionalEdgeInsets(top: -reach, leading: -reach, bottom: -reach, trailing: -reach)
        layout.decorationItems.append(item)
    }

    /// After a commit: lays the list out again where a card's outer shadow
    /// came, went or changed its reach, or the regions the list's insets
    /// are measured from changed, then casts every card's shadows.
    func castCardShadows() {
        shadowsOwed = false
        hasActiveCardShadows = (0..<numberOfSections).contains { card($0)?.boxShadows.isEmpty == false }
        let references = insetsReferences
        if referLayoutInsets(references[0]) || references != referred || (0..<numberOfSections).contains(where: { outerReach($0) != decorated[$0] }) {
            collectionViewLayout.invalidateLayout()
            layoutIfNeeded()
        }
        if hasActiveCardShadows || !insets.isEmpty { paintCardShadows() }
    }

    /// A section's card, its shadows and its box: the frames its first and
    /// last rows span, including rows outside the viewport.
    private func shadowedCard(_ section: Int) -> (node: NodeView, shadows: [BoxShadowSpec], box: CGRect)? {
        guard section < numberOfSections else { return nil }
        let count = numberOfItems(inSection: section)
        guard count > 0, let node = card(section) else { return nil }
        let shadows = node.boxShadows
        guard !shadows.isEmpty,
              let first = layoutAttributesForItem(at: IndexPath(item: 0, section: section)),
              let last = layoutAttributesForItem(at: IndexPath(item: count - 1, section: section)) else { return nil }
        return (node, shadows, first.frame.union(last.frame))
    }

    /// UIKit paints the card as cell backgrounds: its outer shadows are its
    /// section's decoration, its inset shadows a slice in each visible cell.
    private func paintCardShadows() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        for case let view as CardShadowView in subviews {
            let shadowed = shadowedCard(view.section)
            let outer = shadowed?.shadows.filter { !$0.inset } ?? []
            view.caster.isHidden = outer.isEmpty
            guard let node = shadowed?.node, let whole = shadowed?.box, !outer.isEmpty else { continue }
            let box = convert(whole, to: view)
            view.caster.cast(box: box, outline: node.boxShadowShape(in: box), shadows: outer.map {
                (node.boxShadowShape(in: box, spread: $0.spread), $0)
            })
        }
        var used = 0
        for section in 0..<numberOfSections {
            guard let shadowed = shadowedCard(section) else { continue }
            let (node, shadows, box) = shadowed
            let inner = shadows.filter(\.inset)
            guard !inner.isEmpty else { continue }
            // Each visible cell shows its slice above its background and
            // below its content; the caster still uses the whole card.
            for path in indexPathsForVisibleItems where path.section == section {
                guard let cell = cellForItem(at: path) else { continue }
                if used == insets.count {
                    let clip = CALayer(), caster = InsetShadowCaster()
                    clip.masksToBounds = true; clip.addSublayer(caster)
                    insets.append((clip, caster))
                }
                let (clip, caster) = insets[used]; used += 1
                cell.contentView.layer.insertSublayer(clip, at: 0)
                clip.frame = cell.contentView.bounds
                let local = cell.contentView.convert(box, from: self)
                caster.cast(box: local, padding: node.boxShadowShape(in: local), shadows: inner.map {
                    (node.boxShadowShape(in: local, spread: $0.spread, inset: true), $0)
                })
            }
        }
        for inset in insets[used...] { inset.clip.removeFromSuperlayer() }
        insets.removeSubrange(used...)
    }
}

/// A card's outer shadows, as its section's background decoration
/// (`GroupedCollectionView.decorate`).
final class CardShadowView: UICollectionReusableView {
    static let kind = "exact-card-shadow"
    let caster = ShadowCaster()
    private(set) var section = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        layer.addSublayer(caster)
    }
    required init?(coder: NSCoder) { nil }

    override func apply(_ attributes: UICollectionViewLayoutAttributes) {
        super.apply(attributes)
        section = attributes.indexPath.section
    }
}

#endif
