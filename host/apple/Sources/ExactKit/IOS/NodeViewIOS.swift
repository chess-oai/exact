// One UIView per kernel node (the UIKit presenter's node — the AppKit
// presenter's shape on UIKit, LLP 1008 §9): nothing flips (UIKit's origin
// is the top-left already); a scroll container is a UIScrollView; a press
// is a touch down and up inside the bounds, and a touch on a node without
// a handler goes up the responder chain as a DOM click bubbles; transforms
// and opacity come from presentation values, about the center. Everything
// a node reaches beyond itself — the text engine, the canvases, the web
// views — it reaches through its presenter's session (LLP 1031 D1).
#if os(iOS) || os(tvOS)
import ImageIO
import UIKit

package final class NodeView: UIView, UITextViewDelegate, UITextFieldDelegate, UIScrollViewDelegate, UIGestureRecognizerDelegate {
    /// The kernel's id; a parked view takes a new row's and a new incarnation (`NodePool`, LLP 1068 §4.9).
    package var id: UInt32
    /// Last opacity presented by the motion engine, before press dimming or filter indirection.
    package var presentedOpacity: CGFloat = 1
    // The flags, together after `id`: each `Bool` between wider fields
    // took a word of its own, and every view pays its stored properties
    // (a 768-byte block, from 1,024).
    var intersectListening = false
    var clipboardListening = false
    var paintLifted = false
    var paintGhost = false
    /// The box is `draw(_:)`'s to paint: Core Animation cannot say it (`applyBoxLayer`).
    var boxDrawn = false
    /// The key is set and paints the whole paragraph (not a band of it).
    private(set) var textRasterWhole = false
    var textRasterReady = false { didSet { if oldValue != textRasterReady { presenter?.noteOwedText(self) } } }
    var textRasterFailed = false { didSet { if oldValue != textRasterFailed { presenter?.noteOwedText(self) } } }
    /// `draw(_:)` painted fallback text into this view's backing store while no raster was shown.
    var drewFallbackText = false
    var proseMarker: CATextLayer?
    var textLayoutValid = false
    /// Whether a frame has shown it where it is (`Presenter.showed`).
    var shown = Shown.uncopied, awaitingShown = false
    /// What the host's own writers hid (a covered route, a tab a native control
    /// stands in for, a placement); a `display: none` box is hidden besides, as
    /// CSS removes it with its subtree, or its texts paint at its 0×0 frame's
    /// origin (recipes F19). Reading says whether it is hidden, for either reason.
    var hostHidden = false
    var groupedOwner = false
    /// It left a parent whose lines reached its fields (`refreshMovedFieldDecorations`).
    var leftDecoratedAncestor = false
    package var pressed = false { didSet { if pressed != oldValue { pressChanged() } } }
    /// A surface control's focus from its touch (SurfaceInput), which the
    /// author did not ask for: it does not keep a later autofocus off
    /// (Accessibility). Tab and `focus(id)` clear it (`chooseFocus`).
    package var focusedBySurfaceTouch = false
    /// Cached `safe-area-bar: region` flag (`ScrollportBarsIOS.swift`).
    package internal(set) var isRegionBar = false
    /// Set by `RasterLoader.load` so `didMoveToWindow` only notifies `rasters` for tracked views.
    package var hasRasterInterest = false
    /// Set by `syncPointerRecognizer` so `releasePointerPresses` skips `gestureRecognizers` on plain views.
    var hasPointerRecognizer = false
    /// A native swipe row's scroll container (`swipeContent`, LLP 1008 §9)
    /// waits for its UIScrollView. UIKit's swipe cell, not the scroll, takes
    /// the row's touches (`SwipeActionsHost`), and a closed row's content
    /// sits at the scroll's start, as it does at rest on the web: the
    /// children live in the node itself, clipped as the scroll would clip
    /// them. The scroll view comes when something needs it (`needScroll`):
    /// the swipe host refusing the row (the scroll is then the swipe), an
    /// authored scroll position or `scroll` handler, the agent's wheel, a
    /// reveal. A list builds each row without a scroll view, its
    /// recognizers, and its registration with the window.
    var swipeOwner = false { didSet { if oldValue && !swipeOwner { syncScroll() } } }
    private(set) var scrollNeeded = false
    package var incarnation = NodePool.issue()
    /// Bumped where a touch's press contact here is cancelled for good
    /// (moved, out of the window, disabled, made inert): a captured agent
    /// press (`PressPath`) ends there too, even if the change is undone.
    var pressEpoch: UInt64 = 0
    var pressCancellationEpoch: UInt64 = 0
    weak var recognizedPress: RecognizedPress?
    // Twice the kernel rank; transients never overwrite the authored answer.
    var rank: Int64 = 0
    weak var paintParent: PaintView?
    var firstDraw: DrawReceipt?
    package let kind: String
    package var inlineText: [InlineText] = [] { didSet { tintFlags &= ~0b01100; hasInlineContextPopover = inlineText.contains { $0.props["contextPopover"]?.isEmpty == false }; hasInlineLink = inlineText.contains { $0.props["href"].map(NodeView.hasLinkMenu) == true }; hasInlineHitSlop = inlineText.contains(where: \.hasHitSlop); if hasInlineContextPopover || hasInlineLink { presenter?.inlineMenuTexts.insert(id) } else { presenter?.inlineMenuTexts.remove(id) } } }
    /// A run names a context popover, is a link with the host's own menu (`hasLinkMenu`), or carries `-exact-hit-slop`.
    private(set) var hasInlineContextPopover = false, hasInlineLink = false, hasInlineHitSlop = false
    /// The rarely set fields (`NodeExtrasIOS.swift`); nil until one is set.
    var extras: NodeExtras?
    /// A box's gradient and shadows (`NodePaintExtras`); nil until one is set.
    var paintExtras: NodePaintExtras?
    /// A transform, an image, paint ghosts, a scroll's extent (`NodeAside`); nil until one is set.
    var aside: NodeAside?
    package override class var layerClass: AnyClass { NodeLayer.self }
    /// A uniform border under the children, where they can reach it.
    var boxBorder: CALayer?
    /// A paragraph's specs and raster, apart from the view (`TextSpecs`);
    /// nil for a node that never had text.
    var specs: TextSpecs?
    var textRasterKey: TextRasterKey? {
        get { specs?.rasterKey }
        set {
            if newValue != nil || specs != nil { textMore.rasterKey = newValue }
            if newValue == nil { specs?.rasterNamespace = nil }
            textRasterWhole = newValue.map { $0.clip == nil } ?? false
            presenter?.noteOwedText(self)
        }
    }
    var storedProps: [String: String] = [:]
    package var props: [String: String] {
        get { storedProps }
        set {
            let wasEmpty = storedProps.isEmpty
            storedProps = newValue
            if !wasEmpty || !newValue.isEmpty { presenter?.propsChanged(self) }
        }
    }
    /// Rebind clears props without notifying the presenter: the next create op's `applyProps` immediately sets them.
    func clearPropsForRebind() {
        let hadAriaDisabled = storedProps["accessibilityDisabled"] != nil
        storedProps.removeAll(keepingCapacity: true)
        if hadAriaDisabled, let p = presenter { AriaCarriers.note(self, of: p) }
    }
    /// Per-property dirty bits for UIKit accessibility storage, so `NodePool.rebind`
    /// and `applyProps` skip ObjC associated-object lookups on untouched fields.
    enum A11yDirty {
        static let element: UInt8 = 1 << 0
        static let traits: UInt8 = 1 << 1
        static let value: UInt8 = 1 << 2
        static let hint: UInt8 = 1 << 3
        static let modal: UInt8 = 1 << 4
        static let expanded: UInt8 = 1 << 5
        static let labelOrId: UInt8 = 1 << 6
        static let hidden: UInt8 = 1 << 7
    }
    var a11yDirty: UInt8 = 0
    var a11yTouched: Bool { a11yDirty != 0 }
    var storedAccessibilityElement = false
    /// Cached overflow flags updated in `style.didSet`: bit0=clipsOneAxis, bit1=clips, bit2=scrollsX, bit3=scrollsY.
    var overflowFlags: UInt8 = 0
    /// Cached tint and text-decoration bits (`WindowMoveIOS.swift`).
    var tintFlags: UInt8 = 0
    /// Reuse/display flags: associated layoutHits live, `applyStyle` ran once, `NodeLayer.display()` ran, resize needs display, has child NodeViews.
    var hasLayoutHits = false, styleApplied = false, boxLayerDisplayed = false, boxResizeDisplay = true, hasChildNodes = false
    var textStyleEpoch: UInt32 = 0
    package var style: NodeStyle = [:] {
        didSet {
            textStyleEpoch &+= 1
            let hadDec = (tintFlags & 0b10000) != 0, hadHighlight = (tintFlags & 0b100000) != 0
            tintFlags &= ~0b110011
            if oldValue["text_decoration_line"] != style["text_decoration_line"]
                || oldValue["text_decoration_style"] != style["text_decoration_style"]
                || oldValue["text_decoration_color"] != style["text_decoration_color"]
                || oldValue["text_decoration_thickness"] != style["text_decoration_thickness"] {
                Self.textTemplateEpoch &+= 1
            }
            let hasDec = style["text_decoration_line"]?.string.map { !$0.isEmpty && $0 != "none" } ?? false
            if hasDec { tintFlags |= 0b10000 }
            if hadDec != hasDec { presenter?.decoratedNodeCount += hasDec ? 1 : -1 }
            let hasHighlight = (style["accent_color"]?.tintAlpha ?? 1) < 1
            if hasHighlight { tintFlags |= 0b100000 }
            if hadHighlight != hasHighlight { presenter?.highlightAccentCount += hasHighlight ? 1 : -1 }
            if oldValue["display"] != style["display"] { Self.scrollLayoutEpoch &+= 1; syncScrollEndLayoutBoxes() }
            if isRegionBar || style["safe_area_bar"] != nil { syncRegionBar() }
            if style.isEmpty { overflowFlags = 0; return }
            let ox = style["overflow_x"]?.string ?? "visible", oy = style["overflow_y"]?.string ?? "visible"
            var f: UInt8 = 0
            if kind == "text" {
                // Paragraphs paint their own text and have no child views to scroll (AppKit `ownScroller`):
                // any non-visible overflow clips the box instead of wrapping it in an empty scroll view.
                if ox != "visible" || oy != "visible" { f |= 2 }
            } else {
                if (ox == "clip" && oy == "visible") || (ox == "visible" && oy == "clip") { f |= 1 }
                if ox == "hidden" || ox == "clip" || oy == "hidden" || oy == "clip" { f |= 2 }
                if ox == "scroll" || ox == "auto" { f |= 4 }
                if oy == "scroll" || oy == "auto" { f |= 8 }
            }
            overflowFlags = f
        }
    }
    /// Whether the host hid this view, whatever CSS's `display` says: what a
    /// projection or a placement saves and restores, since `isHidden` also
    /// reads `display: none` (review B1: restoring that wrote CSS's bit into
    /// the host's and kept the view hidden once it was displayed). Setting it
    /// is the host's word even while `display: none` hides the view, where the
    /// `isHidden` setter reads a hide as a restored save and drops it.
    package var hiddenByHost: Bool {
        get { hostHidden }
        set { hostHidden = newValue; isHidden = newValue }
    }
    /// Whether author styles or disclosure state hide this view, apart from native projection hiding (`hostHidden`).
    var hiddenByAuthor: Bool {
        style["display"]?.string == "none" || props["fixedHidden"] == "true" || disclosureHidden
    }
    package override var isHidden: Bool {
        get { super.isHidden }
        set {
            // Writing back "hidden" that only CSS's `display: none` made is not
            // the host's word (a save of `isHidden` restored; review B1): a
            // projection that means it hides again on its next pass, or sets
            // `hiddenByHost` once.
            let css = style["display"]?.string == "none" || props["fixedHidden"] == "true"
            if !(newValue && css && !hostHidden && super.isHidden) { hostHidden = newValue }
            let hidden = hostHidden || css || disclosureHidden
            // UIKit's setter walks the subtree's backdrop masks and accessibility
            // even when the value stands (a list hiding its hidden sections every batch).
            guard super.isHidden != hidden else { return }
            super.isHidden = hidden
            coverHiddenChanged()
            if !hidden {
                presenter?.shownAgain(self); materializeAppearingGlass()
                presenter?.session?.rasters?.affected(under: self)
                presenter?.session?.rasters?.destinationsChanged(under: self)
            } else {
                cancelPressContact()
                presenter?.handOffHiddenPointers(under: self)
                presenter?.session?.rasters?.leftScreen()
            }
        }
    }
    package var handlers: Set<String> = [] {
        didSet {
            if handlers == oldValue {
                if !handlers.isEmpty {
                    presenter?.chrome.noteHandlers(id, handlers)
                    trackClipboardHandlers(true)
                    trackIntersections()
                }
                return
            }
            presenter?.chrome.noteHandlers(id, handlers)
            trackClipboardHandlers(true)
            trackIntersections()
            updateContextGestures()
            updateSwipeGesture()
            updateLayoutPan()
            updateMaterial()
            updateRefresh()
            if handlers.contains("scroll") || handlers.contains("scrollend") { needScroll() }
            #if !os(tvOS)
            updateDiscreteSwipe()
            updateReportingPinch()
            syncHoverRecognizer()
            #endif
            video?.update() // the media events the player reports
        }
    }
    package func allowsTouchPan(_ velocity: CGPoint) -> Bool {
        let action = style["touch_action"]?.string ?? "auto"
        if action == "auto" || action == "manipulation" { return true }
        let values = action.split(separator: " ")
        if abs(velocity.x) > abs(velocity.y) {
            return values.contains("pan-x") || values.contains(velocity.x < 0 ? "pan-right" : "pan-left")
        }
        return values.contains("pan-y") || values.contains(velocity.y < 0 ? "pan-down" : "pan-up")
    }
    func updateSwipeGesture() {
        if SwipeRecognition.hears(handlers), swipeRecognizer == nil {
            let gesture = UIPanGestureRecognizer(target: self, action: #selector(swiping(_:)))
            #if !os(tvOS)
            gesture.maximumNumberOfTouches = 1
            #endif
            gesture.delegate = self
            addGestureRecognizer(gesture)
            swipeRecognizer = gesture
        } else if !SwipeRecognition.hears(handlers), let gesture = swipeRecognizer {
            cancelSwipeAndHandoff()
            removeGestureRecognizer(gesture)
            swipeRecognizer = nil
        }
    }
    package override func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
        if gesture === layoutPanRecognizer, let pan = gesture as? UIPanGestureRecognizer {
            guard SwipeInput.allows(self) else { return false }
            let action = style["touch_action"]?.string ?? "auto"
            // An explicit native pan axis belongs to the scroller. Keep the
            // existing unqualified pan behavior for auto and manipulation.
            if action == "auto" || action == "manipulation" { return true }
            let velocity = pan.velocity(in: self)
            let direction = velocity == .zero ? pan.translation(in: self) : velocity
            return direction == .zero || !allowsTouchPan(direction)
        }
        if let reorder = presenter?.reorders.shouldBegin(self, gesture) { return reorder }
        if let drag = DragLink.installed?.shouldBegin(self, gesture) { return drag }
        if gesture === discreteSwipe { return SwipeInput.allows(self) }
        if gesture === swipeRecognizer, let pan = gesture as? UIPanGestureRecognizer {
            let velocity = pan.velocity(in: window)
            // Where the finger landed: the translation leaves out the travel
            // before recognition, so a swipe from x = 2 read as starting past
            // the edge and a back swipe over a message became a reply.
            let start = swipeDownX ?? pan.location(in: window).x - pan.translation(in: window).x
            return !disabled && start >= Gesture.edge && SwipeRecognition.accepts(x: Double(velocity.x), y: Double(velocity.y), presentedX: Double(translate.x), right: handlers.contains("swiperight"), left: handlers.contains("swipeleft")) && !allowsTouchPan(velocity)
        }
        return super.gestureRecognizerShouldBegin(gesture)
    }
    @objc func swiping(_ gesture: UIPanGestureRecognizer) { handleSwipe(gesture) }
    package func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        if CanvasInputs.owns(touch.view) { return false }
        if let passing = passingReceive(gestureRecognizer, touch) { return passing }
        if gestureRecognizer === swipeRecognizer, gestureRecognizer.numberOfTouches == 0 { swipeDownX = touch.location(in: window).x }
        if stopsAtPress(gestureRecognizer), pressBoundary(touch, presses: !passesPress(gestureRecognizer)) { return false } // LLP 1057.001 rule 3
        #if os(iOS)
        if gestureRecognizer === contextRecognizer, !hearsLongPress(on: touch.view, at: touch.location(in: self)) { return false }
        #endif
        if hitsNativeEditor(touch.view) { return false }
        var hit = touch.view
        while let current = hit, current !== self {
            #if os(iOS)
            if gestureRecognizer === heightRecognizer, let scroll = current as? UIScrollView,
               let sheet = gestureRecognizer as? SheetScrollGesture {
                if scroll === scrollView { return sheet.receive(touch, in: scroll) }
                if let rail = scroll as? ScrollView, rail.scrollsX && !rail.scrollsY {
                    hit = current.superview
                    continue
                }
            }
            #endif
            if (gestureRecognizer === heightRecognizer || gestureRecognizer === transformRecognizer || gestureRecognizer === transformContact?.pinchRecognizer), current is UIScrollView { return false }
            hit = current.superview
        }
        if gestureRecognizer === transformRecognizer { transformContact?.panReceived(touch, at: touch.location(in: window)) }
        if gestureRecognizer === reorderPan, gestureRecognizer.numberOfTouches == 0 { reorderByPointer = touch.type == .indirectPointer }
        return true
    }
    /// A nested editor owns its selection gestures, including read-only
    /// text. Plain gestures and native context menus use the same boundary.
    package func hitsNativeEditor(_ view: UIView?) -> Bool { Self.nativeEditor(view, below: self) }
    /// Whether `view` is in a native editor's view below `boundary`, which
    /// owns its selection gestures.
    static func nativeEditor(_ view: UIView?, below boundary: UIView) -> Bool {
        var hit = view
        while let current = hit, current !== boundary {
            if current is UITextView || current is UITextField { return true }
            hit = current.superview
        }
        return false
    }
    /// Whether a touch on `view` is native input's, which an ancestor's
    /// long press or double tap never takes, below `boundary`: a canvas that
    /// takes its own touches (`CanvasInputs`), or a native editor.
    static func nativeInputOwns(_ view: UIView?, below boundary: UIView) -> Bool {
        CanvasInputs.owns(view) || nativeEditor(view, below: boundary)
    }
    weak package var presenter: Presenter? {
        didSet {
            trackIntersections(previous: oldValue)
            if clipboardListening { oldValue?.clipboardHandlerCount -= 1; clipboardListening = false }
            trackClipboardHandlers(true)
            oldValue?.owedText.remove(id)
            oldValue?.movingText.remove(id)
            presenter?.noteOwedText(self)
        }
    }
    /// The actual scroll port; a native list supplies its collection view.
    /// `scroll` remains the plain scroller that holds authored children.
    package var scrollView: UIScrollView? { extras?.nativeScrollView ?? scroll }
    package var scrollsVertically: Bool { (overflowFlags & 8) != 0 }
    package var ownsScrollDelegate: Bool {
        guard let sv = scrollView else { return false }
        return sv.delegate === (extras?.nativeScrollView == nil ? self : extras?.nativeScrollDelegate)
    }
    package var scroll: ScrollView? {
        didSet {
            if scrollView == nil { presenter?.scrollers.remove(id) }
            else { presenter?.scrollers.insert(id) }
        }
    }
    package var placementHidden: Bool {
        get { extras?.placementHidden ?? false }
        set {
            let oldValue = placementHidden
            if newValue || extras != nil { more.placementHidden = newValue }
            setPlacedTracked(placement != nil || newValue)
            if placementHidden && !oldValue { more.hiddenBeforePlacement = hiddenByHost }
            if placementHidden { isHidden = true }
            else if oldValue { isHidden = extras?.hiddenBeforePlacement ?? false }
            accessibilityElementsHidden = hidesAccessibility
        }
    }
    /// Off the accessibility tree: projected away, inert, or `aria-hidden`.
    package var hidesAccessibility: Bool {
        placementHidden || props["inert"] == "true" || props["accessibilityElementsHidden"] == "true"
    }
    /// The assigned flag before placeholder suppression, for save and restore.
    package var storedAccessibilityElementsHidden: Bool { super.accessibilityElementsHidden }
    package override var accessibilityElementsHidden: Bool {
        get { super.accessibilityElementsHidden || isEmptyPanelPlaceholder || presenter?.navigation.searchCovers(self) == true }
        set { if newValue { a11yDirty |= A11yDirty.hidden }; super.accessibilityElementsHidden = newValue }
    }
    /// Marked before `becomeFirstResponder` runs: its `focus` handler can
    /// mount an autofocus field, whose pass must see the mark.
    @discardableResult
    func takeSurfaceTouchFocus() -> Bool {
        focusedBySurfaceTouch = true
        if becomeFirstResponder() { return true }
        focusedBySurfaceTouch = false
        return false
    }
    /// The press's feedback (LLP 1061 D2) and the author's pressed paint
    /// (D7), made at a node's first press: most nodes are never pressed, and
    /// inline the two were 200 of a node's 1,336 bytes, a 1,536-byte block
    /// where without them it takes one of 1,280.
    private final class Pressing {
        var feedback = PressFeedback()
        var paint = PressPaint()
    }
    private var pressing: Pressing?
    private var pressingMade: Pressing {
        if let pressing { return pressing }
        let made = Pressing()
        pressing = made
        return made
    }
    var press: PressFeedback {
        get { pressing?.feedback ?? PressFeedback() }
        set { if pressing != nil || !newValue.atRest { pressingMade.feedback = newValue } }
        _modify {
            if let pressing { yield &pressing.feedback; return }
            var feedback = PressFeedback()
            yield &feedback
            if !feedback.atRest { pressingMade.feedback = feedback }
        }
    }
    var pressPaint: PressPaint {
        get { pressing?.paint ?? PressPaint() }
        set { if pressing != nil || !newValue.atRest { pressingMade.paint = newValue } }
        _modify {
            if let pressing { yield &pressing.paint; return }
            var paint = PressPaint()
            yield &paint
            if !paint.atRest { pressingMade.paint = paint }
        }
    }
    package var disabled: Bool { props["disabled"] == "true" }
    /// HTML inertness covers the subtree, including direct agent activation.
    package var inert: Bool { presenter?.modals.inertBehind(self) == true || presenter?.navigation.searchCovers(self) == true || authoredInert }
    /// Inert by an `inert` attribute at or above it, whatever is presented:
    /// what an event bubbling out of a presentation still reaches.
    package var authoredInert: Bool {
        if let presenter, presenter.chrome.ids("inert").isEmpty { return false }
        // Its logical ancestors, a presented route's included (LLP 1123 D2)
        return (presenter?.logicalAncestry(of: self) ?? sequence(first: self as UIView, next: \.superview))
            .contains { ($0 as? NodeView)?.props["inert"] == "true" }
    }
    /// Images loaded since launch (smoke reporting).
    /// The session's text engine (LLP 1031 D12: the catalog is the session's).
    package var text: TextEngine? { presenter?.session?.text }
    package var canvases: Canvases? { presenter?.session?.canvases }

    /// A node with focus, blur, or key handlers takes the focus (an input's
    /// field does by itself): the web's rule that only a focusable element
    /// hears these. Keys come from a hardware keyboard (`pressesBegan`).
    /// UIKit's focus search finds what UIKit can focus (`FocusSearch`).
    package override func didAddSubview(_ subview: UIView) { super.didAddSubview(subview); settleAlone(); if subview !== extras?.boxExtension?.view { keepExtensionLast(); if subview !== metal { FocusSearch.joined(subview) } } }
    /// A hidden element is not exposed. Children stay in the tree: this is
    /// not `accessibilityElementsHidden`, which would hide them too.
    package override var isAccessibilityElement: Bool {
        get {
            guard !hasSvgInteractiveAccessibility else { return false }
            guard kind == "native" else { return accessibilityExposed && (super.isAccessibilityElement || isReorderAccessibilityButton || isTableCellElement) }
            // A native module's box (LLP 1024): the module's own elements
            // when its view has some; else the box, named by the Contract.
            return accessibilityExposed && (super.isAccessibilityElement || authoredLabel != nil) && presenter?.session?.natives.speaksForItself(self) != true
        }
        set {
            super.isAccessibilityElement = newValue
            storedAccessibilityElement = newValue
            if newValue { a11yDirty |= A11yDirty.element }
        }
    }
    /// What UIKit holds, which the getter hides for a node that is hidden or native: what a pool rebind clears
    var heldAccessibilityElement: Bool { storedAccessibilityElement }
    /// Cached `accessibilityTraits` avoiding UIKit AX runtime lookups on hot paths.
    var heldAccessibilityTraits: UIAccessibilityTraits {
        let base: UIAccessibilityTraits = (a11yDirty & A11yDirty.traits) != 0 ? (extras?.storedAccessibilityTraits ?? []) : []
        return base.union(derivedAccessibilityTraits)
    }
    // Every writer of what a reused view must not keep marks its bit in `a11yDirty` in its setter, whichever path
    // writes it (the props, a referenced name, a description's hint, the modal pass), so the props path and a pool
    // rebind clear it: these, `isAccessibilityElement`'s above, and `accessibilityLabel`'s and `accessibilityTraits`'s
    package override var accessibilityValue: String? {
        get { super.accessibilityValue }
        set { super.accessibilityValue = newValue; if newValue != nil { a11yDirty |= A11yDirty.value } }
    }
    package override var accessibilityHint: String? {
        get { super.accessibilityHint }
        set { super.accessibilityHint = newValue; if newValue != nil { a11yDirty |= A11yDirty.hint } }
    }
    package override var accessibilityViewIsModal: Bool {
        get { super.accessibilityViewIsModal }
        set { super.accessibilityViewIsModal = newValue; if newValue { a11yDirty |= A11yDirty.modal } }
    }
    /// Semantic groups name their contents without combining their accessible elements.
    package override var accessibilityContainerType: UIAccessibilityContainerType {
        get { authoredContainerType ?? super.accessibilityContainerType }
        set { super.accessibilityContainerType = newValue }
    }
    /// It hears focus, blur, keys or clipboard events (`focusEvents`), names a tabindex, or is a canvas taking input
    private var asksForFocus: Bool { presenter?.reorders.takesKeys(self) == true || explicitTabIndex != nil || canvases?.wantsInput(id) == true || hearsFocusEvents }
    /// A tap focuses only a node that asked for focus: UIKit's buttons never become first responder from a
    /// touch, though Tab and `focus(id)` reach them
    var focusesOnPress: Bool { canBecomeFirstResponder && asksForFocus }
    /// Temporary hook observed during a declined legacy `tabContainer` offer so explicit
    /// `resignFirstResponder()` under a focusable `NodeView` ancestor is still distinguished
    /// from involuntary view detachment.
    package static var onFirstResponderRebaseQuery: ((NodeView) -> Void)?
    package override var canBecomeFirstResponder: Bool {
        NodeView.onFirstResponderRebaseQuery?(self)
        return !formDisabled && !inert && !cssVisibilityHidden && !isHidden && field == nil && textArea == nil && (kind == "button" || isNativeButton || isRadio || asksForFocus)
    }
    package override func becomeFirstResponder() -> Bool {
        guard !formDisabled, !inert, !cssVisibilityHidden, !keepsFocus(from: self) else { return false }
        let ok = super.becomeFirstResponder()
        if ok { presenter?.collections.pinsChanged(); if !isFormEditor { inputCanvas?.canvasInput?.focused() } }
        if ok, presenter?.menus.focus.quiet != true { presenter?.focus(id) } // a menu's set-aside focus returns quietly (MenuFocusIOS)
        return ok
    }
    package override func resignFirstResponder() -> Bool {
        let ok = super.resignFirstResponder()
        if ok { showFocusRing(false) }
        if ok { presenter?.collections.pinsChanged() }
        if ok, !isFormEditor { inputCanvas?.canvasInput?.focusLeft() }
        if ok, presenter?.menus.focus.quiet != true { presenter?.blur(id) }
        return ok
    }
    #if os(iOS)
    /// A focused node is not text entry, as the view's shortcut focus is not
    /// (ExactViewIOS): a menu that reloads its responder's input views (a
    /// `select`'s) raised the software keyboard over its options once a
    /// press had left a button focused (polls, LLP 1116 D2). A canvas
    /// taking input keeps the system's.
    private static let noKeyboard = UIView(frame: .zero)
    package override var inputView: UIView? { isFirstResponder && canvases?.wantsInput(id) != true ? Self.noKeyboard : nil }
    #endif
    /// A hardware keyboard's Tab and Shift-Tab move the focus through the
    /// sequential order, as macOS's key-view loop does (`Presenter.moveFocus`);
    /// Enter and Space then press (`pressesBegan`). UIKit gives text inputs a
    /// Tab of their own, so these take priority; the web's Tab leaves a
    /// textarea too. A field's or textarea's chain reaches its node's.
    package override var keyCommands: [UIKeyCommand]? { (super.keyCommands ?? []) + NodeView.tabCommands }
    static let tabCommands: [UIKeyCommand] = [(UIKeyModifierFlags(), #selector(NodeView.focusNextNode)), (.shift, #selector(NodeView.focusPreviousNode))].map {
        let command = UIKeyCommand(input: "\t", modifierFlags: $0.0, action: $0.1)
        command.wantsPriorityOverSystemBehavior = true
        return command
    }
    @objc func focusNextNode() { presenter?.moveFocus(backward: false) }
    @objc func focusPreviousNode() { presenter?.moveFocus(backward: true) }
    /// The keyboard moved the focus here (Tab, an arrow in a radio group, or an action's
    /// `focus()` while a hardware keyboard drives), or a focus it moved comes back (`MenuFocus`,
    /// `CarriedFocus`, `GlassGroups.moving`, a closed dialog sheet): its ring, unless a `focus`
    /// handler has already sent the focus on (`Presenter.focusElement`).
    package func keyboardFocused() { if isFirstResponder { showFocusRing(true) } }
    /// The ring a keyboard-focused control shows, as the web's `:focus-visible`
    /// and AppKit's focus ring do: drawn when the keyboard drives focus, never
    /// for a touch; feeds `:focus-visible` looks and `updateFocusRing()` (`NativeFieldsIOS.swift`).
    func showFocusRing(_ shown: Bool) {
        if focusVisible != shown { focusVisible = shown } else { updateFocusRing() }
    }
    override var hasKeyboardFocusRing: Bool { focusVisible }
    override func restoreKeyboardFocusRing() { keyboardFocused() }
    package override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        #if os(tvOS)
        if remoteSelect(presses, down: true) { return }
        #endif
        let presses=pressedControls(presses,down:true)
        if presses.isEmpty {return}
        // The focus's `key` handlers and its ancestors' (KeyEvents.swift); an
        // ancestor UIKit passes the presses up to dispatches none again. In a
        // world's canvas they hear a key before the world, and one that
        // prevents it keeps it, as macOS's `routeKey` and the web order them
        // (the platformer's diary, R8).
        let nodeRef = NodeRef(wrappedValue: self)
        let name = presses.first?.key.map(NodeView.keyName)
        let held = presses.first?.key.map { KeyCodes.held($0.modifierFlags) } ?? ""
        if !formDisabled, isFirstResponder, let key = presses.first?.key, let name {
            if hardwareKey(key, down: true) { return }
            guard nodeRef.wrappedValue === self else { return }
            if presenter?.controls.roleKey(self, name, held: held) == true || presenter?.controls.radioKey(self, name, held: held) == true { return }
            guard nodeRef.wrappedValue === self else { return }
        }
        if inputCanvas?.canvasInput?.presses(presses, down: true, source: self) == true { return }
        guard nodeRef.wrappedValue === self else { return }
        if let name, activateKey(name) { return }
        guard nodeRef.wrappedValue === self else { return }
        super.pressesBegan(presses, with: event)
    }
    package override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        #if os(tvOS)
        if remoteSelect(presses, down: false) { return }
        #endif
        let presses=pressedControls(presses,down:false)
        if presses.isEmpty {return}
        // The release's `keyup` handlers, as `pressesBegan` the down's.
        let nodeRef = NodeRef(wrappedValue: self)
        if !formDisabled, isFirstResponder, let key = presses.first?.key {
            _ = hardwareKey(key, down: false)
            guard nodeRef.wrappedValue === self else { return }
        }
        if inputCanvas?.canvasInput?.presses(presses, down: false, source: self) != true { super.pressesEnded(presses, with: event) }
    }
    package override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let presses=pressedControls(presses,down:false)
        if presses.isEmpty {return}
        if inputCanvas?.canvasInput?.presses(presses, down: false, source: self) != true { super.pressesCancelled(presses, with: event) }
    }
    /// A pointer over the node (an iPad's trackpad or mouse; a phone has
    /// none): `hover` in and out.
    var hadFormActionRefs = false
    var actionSummary: UIAccessibilityElement?
    package override var accessibilityElements: [Any]? {
        get { svgAccessibilityChildren() ?? textAccessibilityChildren() ?? childrenWithActions(tableElementsInDrawnOrder ?? super.accessibilityElements ?? presenter?.navigation.lifted?.accessibilityElements(of: self) ?? NodeView.emptyBoxAccessibility(of: self)) }
        set { super.accessibilityElements = newValue }
    }
    /// A text field's Enter as a key (its characters are its `input`, the
    /// Enter commits its `change`), then what Return does (`textFieldShouldReturn`).
    package func textFieldShouldBeginEditing(_ textField: UITextField) -> Bool { applyPadBar(); return !disabled && !inert }
    package func textViewShouldBeginEditing(_ textView: UITextView) -> Bool { !disabled && !inert }

    package func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        presenter?.focusAsked = nil
        guard !disabled, !inert else { return false }
        if presenter?.fieldSelections.isComposing(self) == true {
            if textField.markedTextRange != nil { textField.unmarkText() }
            finishCompositionIfEnded(text: textField.text ?? "")
        }
        // The software keyboard's Return is a key the handlers hear first (a
        // hardware one's they heard in `pressesBegan`); prevented, it neither
        // commits nor submits.
        if (textField as? TextField)?.heard != "Enter", presenter?.keyDown(at: self, "Enter") == true { return false }
        presenter?.commitEdit(id, textField.text ?? "", change: handlers.contains("change"))
        // Return runs the field's `submit`, then puts the keyboard away, as
        // a hand-built field's delegate resigns it (LLP 1115.000 D9.2),
        // unless that action focused this field again: "add another" keeps
        // the keyboard and never lets go of it on the way. Next moves to the
        // next field instead, and from the last one puts the keyboard away,
        // but only from where the action left the focus. When another field
        // took the keyboard, or a `focus()` waits to be delivered (a field
        // not mounted yet, a transition, a sheet presenting), the action
        // moved the focus and Next adds nothing; Android returns there too
        // if a handler moved the focus (`hosted.rs`). A refused or cancelled
        // `focus()` moved nothing, and nor did one on this field.
        if handlers.contains("submit") { presenter?.submit(id) }
        if props["enterKeyHint"] == "next", textField.isFirstResponder, presenter?.pendingFocusNode == nil,
           presenter?.focusNextField(after: self) == true { return false }
        if presenter?.focusAsked !== self, textField.isFirstResponder { textField.resignFirstResponder() }
        return false
    }


    /// The view is gone: no load in flight may report for it.
    package func forget() {
        presenter?.fieldSelections.retireComposition(self)
        afterScrollAnimation = nil
        authoredScrollAnimating = false
        resetScrollSnap()
        layoutHits = nil
        if let outer = pageScroller { KeyboardDrag.bind(outer, to: nil) } // the scroller that scrolled for it is no longer its
        ControlBars.left(self)
        holdGone() // out of the map: a hold on it is let go (HeldState.swift)
        cancelPressContact()
        retireActiveLayoutPan()
        handOffPointerContacts()
        releasePointerPresses()
        if let previousTransform = transformHold { transformHold = nil; DispatchQueue.main.async { previousTransform.cancel() } }
        detachTransformGestures()
        if let previousHeight = heightHold { heightHold = nil; DispatchQueue.main.async { previousHeight.cancel() } }
        if swipeHold != nil || swipeHandoffTarget != nil { cancelSwipeAndHandoff() }
        if let prior = panSwipeHold { panSwipeHold = nil; panSwipeTarget = nil; panSwipeArmed = false; DispatchQueue.main.async { prior.cancel() } }
        extras?.textAX = nil
        presenter?.forgetParagraph(self)
        if let p = presenter, !p.oneAxisClips.isEmpty { p.oneAxisClips.remove(ObjectIdentifier(self)) }
        cancelSurfaceControls()
        if kind != "canvas", presenter?.session?.canvases.isEmpty == false, let owner = canvasFocusOwner() {
            owner.inputCanvas?.canvasInput?.focusLeft()
        }
        invalidateText()
        cachedTextLayout = nil
        dropTextRaster()
        if let parked = paintExtras?.parkedSvgScene {
            paintExtras?.parkedSvgScene = nil
            presenter?.svg?.dropParked(parked)
        }
        loadGeneration += 1
        presenter?.session?.rasters?.cancel(id)
        clearEditorReveal()
        buttonRasterView = nil
        raster = nil
        imageSource = nil
        clearSymbol()
        image = nil
        video?.invalidate(); video = nil
        #if os(iOS)
        if let field { presenter?.dragIn?.fieldInvalidated(field) }
        if let textArea { presenter?.dragIn?.fieldInvalidated(textArea) }
        presenter?.dragIn?.dropped(self)
        #endif
        if hasDecorationLine { presenter?.decoratedNodeCount -= 1; tintFlags &= ~0b10000 }
        if (tintFlags & 0b100000) != 0 { presenter?.highlightAccentCount -= 1; tintFlags &= ~0b100000 }
        untrackExtension()
        destroyEmbedded()
        web = nil
        untrackCanvasOverlay(); setPlacedTracked(false)
        presenter = nil
    }

    deinit {
        untrackCanvasOverlay(); setPlacedTracked(false)
        untrackExtension()
        if clipboardListening { presenter?.clipboardHandlerCount -= 1 }
        if isRegionBar { Self.releaseRegionBar() }
    }

    init(id: UInt32, kind: String, presenter: Presenter) {
        self.id = id
        firstDraw = presenter.session?.drawReceipt()
        self.kind = kind
        self.presenter = presenter
        super.init(frame: .zero)
        // The box's background is the layer's (`applyBoxLayer`), never
        // UIView's: UIKit would reapply its own on a trait change.
        isOpaque = false
        // Resize repaints are dispatched selectively in `handleBoundsResize(from:)`.
        #if os(iOS)
        // Multiple simultaneous touches reach `PointerRecognizer` on nodes and their descendants (#3002);
        // `pressContact` stays single-pointer in `PointerIOS.swift`.
        isMultipleTouchEnabled = true
        #endif
        if kind == "canvas", let m = SurfacesLink.installed?.makeMetalView() {
            metal = m
            addSubview(m)
            let o = PlainView(frame: .zero)
            o.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            addSubview(o)
            overlay = o
            trackCanvasOverlay(o)
        }
        if kind == "textarea" { makeTextArea() }
        if kind == "input" { if presenter.fieldsWaiting.contains(id) { fieldWaits = true } else { makeField() } }
        if kind == "video" || kind == "native" { presenter.leaves?.embed(self) } // a video's player, a module's box (LLP 1068 §5.1); a web view waits for the props (`embedFrame`)
    }
    required init?(coder: NSCoder) { nil }

    /// Platform colours follow contrast and level too (LLP 1095 D5). UIKit
    /// keeps a registry of about 700 bytes for each view that registers for
    /// trait changes; this override hears the same changes for none.
    @available(iOS, deprecated: 17.0)
    @available(tvOS, deprecated: 17.0)
    package override func traitCollectionDidChange(_ previous: UITraitCollection?) {
        super.traitCollectionDidChange(previous)
        guard let previous else { return }
        let colorChanged = SystemColor.resolvesDifferently(previous, traitCollection)
        if symbolLayer != nil {
            let listSizeChanged = drawsListSymbol && previous.preferredContentSizeCategory != traitCollection.preferredContentSizeCategory
            if listSizeChanged {
                symbolKey = nil
                updateSymbol()
            } else if colorChanged
                || previous.legibilityWeight != traitCollection.legibilityWeight
                || previous.displayScale != traitCollection.displayScale
                || previous.layoutDirection != traitCollection.layoutDirection {
                refreshSymbolLayer()
            }
        }
        guard colorChanged else { return }
        // A control's accent, a tablist's tint and a grouped list's
        // switches resolve per appearance in their projections.
        if kind == "control" || kind == "list" || ["tablist", "radiogroup"].contains(props["accessibilityRole"] ?? "") {
            presenter?.requestProjectionSync()
        }
        paragraphOwner.invalidateText()
        paragraphOwner.setNeedsDisplay()
        applyStyle(style); refreshGroupedSeparator(); recolorFieldDecorations()
        if focusRing != nil { updateFocusRing() }
        presenter?.flats.appearanceChanged(id)
        // Its paint motion resolves in its own appearance (LLP 1062 D4),
        // a `color-scheme` above it included (LLP 1034 §8).
        presenter?.session?.noteAppearance(self)
        // An `svg`'s paints are resolved into its scene's layers.
        presenter?.svg?.reappear(id, dark: drawsDark, clock: presenter?.session?.clock, tint: viewTint)
        presenter?.requestTextPublication()
        if let presenter, superview === presenter.root { presenter.paintCanvas() }
    }

    package override func willMove(toWindow newWindow: UIWindow?) {
        if isParagraph { presenter?.movingText.insert(id) }
        super.willMove(toWindow: newWindow)
    }

    package override func didMoveToWindow() {
        super.didMoveToWindow()
        handleWindowMove()
    }
    /// Glass content participates in UIKit's interactive effect. Other
    /// materials remain background siblings of the authored children. A
    /// glass group is innermost (`GlassGroup.swift`).
    package var container: UIView { glassGroupView?.contentView ?? baseContainer }
    /// Where layout put this box and where it is drawn (`PixelGridIOS.swift`).
    package var grid: GridPlace?
    /// Whether `applyFrame` has laid this view out (LLP 1145 D5).
    package var hasPresenterFrame = false

    package func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        presenter?.scrollPump.dragBegan(scrollView)
        #if os(iOS)
        presenter?.textSelection.scrollWillBeginDragging(scrollView)
        #endif
        if let session = presenter?.session { session.frameHealth.beginScroll(scrollView, session: session) }
        presenter?.elementScrolls.userScrolled(scrollView) // its own scroller, or a grouped list's collection
        guard scrollView === self.scrollView else { return }
        followingEndAnimated = false; authoredScrollAnimating = false; pageIfPager(scrollView)
        presenter?.collections.animationEnded(id, dragging: true)
        presenter?.collections.userIntent(id, travel: true)
        retainedScrollTop = nil; dropCarriedScroll(); afterScrollAnimation = nil; endScrollToTop(dragging: true)
        if handlers.contains("scrolldragstart") { presenter?.scrollDrag(id, nil) }
        #if os(iOS)
        if swipeOwner { presenter?.swipeActions.paintedBegan(self) }
        #endif
    }

    /// The host is putting a scroller somewhere and back in one turn to read where UIKit lays it out (a tab's
    /// reselect finding the top with the bar open): nothing here hears those offsets, which nothing draws.
    package static var probingScroll = false

    /// A scroll under a canvas repaints it (LLP 1014 D4 c).
    package func scrollViewDidScroll(_ scrollView: UIScrollView) {
        guard scrollView === self.scrollView, let presenter, !Self.probingScroll else { return }
        #if os(iOS)
        if (heightRecognizer as? SheetScrollGesture)?.correctOffset(in: scrollView) == true { return }
        #endif
        if scrollView.scrollsItself { dropCarriedScroll() }
        (scrollView as? ScrollView)?.judgeEnd()
        ControlBars.scrolled(scrollView)
        let post = Presenter.signpostLog.signpostsEnabled ? Presenter.beginScrollSignpost() : nil
        #if DEBUG
        if post != nil { presenter.scrollSignpostIntervals += 1 }
        #endif
        let phase = HostPhases.shared.begin(.scroll)
        defer {
            if let post { Presenter.endScrollSignpost(post) }
            HostPhases.shared.end(phase)
        }
        presenter.collections.advanceScrollSequence(id)
        presenter.scrollPump.sampleScroll(self)
        // The kernel's authored frames already include this content room.
        // Keep the physical UI inset basis, but do not count native padding twice.
        let room = extras?.nativeScrollContentInsets ?? .zero
        let outset = reportedScrollOutset, shift = (scrollView as? ScrollView)?.contentShift ?? .zero
        presenter.onScrolled?(id, Double(scrollView.contentOffset.x + room.left + outset.left - shift.x), Double(scrollView.contentOffset.y + room.top + outset.top - shift.y))
        let wasDeferred = presenter.scrollPump.deferVisibleTextPaint
        presenter.scrollPump.deferVisibleTextPaint = true
        presenter.stickies.scrolled(id); presenter.collections.changed(id, user: true, sequenceAdvanced: true)
        #if os(iOS)
        if swipeOwner, scrollView.isTracking { presenter.swipeActions.paintedScrolled(self) }
        presenter.textSelection.scrolled(scrollView)
        #endif
        presenter.transformGeometry.changed()
        presenter.tipsScrolled()
        presenter.videoVisibility?.changed(in: scrollView)
        if presenter.gradientsMove(in: scrollView) { presenter.reaimFixedGradients() }
        presenter.scrollPump.deferVisibleTextPaint = wasDeferred
        presenter.scrollPump.scrolled(self)
        if presenter.navigation.container === self { presenter.owners.publish() }
        let session = presenter.session
        FrameSampler.scrolled(scrollView, in: session, person: false)
        session?.frameHealth.trackScrolled(scrollView)
        if heldSize != nil { releaseSize() }
        repaintThrough()
        scrollEndMoved(scrollView)
        // User scrolling is already a coherent position. Deliver before the
        // frame paints so authored scroll-linked geometry cannot lag a frame.
        // Layout-generated offsets still coalesce after the batch completes.
        if presenter.applying == false && !dispatchingScrollEvent &&
            (scrollView.isTracking || scrollView.isDecelerating) {
            if !SafeAreaSteps.isStepping { sendScrollEvent() }
            else if incarnation != 0, handlers.contains("scroll") {
                let token = incarnation
                SafeAreaSteps.after(scrollView) { [weak self] in
                    guard let self, self.incarnation == token, !self.dispatchingScrollEvent else { return }
                    self.sendScrollEvent()
                }
            }
        } else { queueScrollEvent() }
    }
    func sendScrollEvent() {
        guard handlers.contains("scroll"), let sv = scrollView,
              presenter?.views[id] === self, hasLayoutBox else { return }
        let base = liveScrollMetrics(sv)
        // A zoomable scroller adds its zoom (LLP 1057.001.000 D2).
        let zoom = extras?.zoom
        let event: [Double] = zoom != nil ? base + [Double(sv.zoomScale)] : base
        // a new port with the same offset is news too: a keyboard that leaves changes only the port.
        guard event != lastScrollEvent else { return }
        if let zoom { zoom.reported.append(event[6]) }
        lastScrollEvent = event; dispatchingScrollEvent = true
        defer { dispatchingScrollEvent = false }
        presenter?.scroll(id, event)
    }
    package func queueScrollEvent() {
        guard incarnation != 0, handlers.contains("scroll"), !scrollEventQueued else { return }
        scrollEventQueued = true
        DispatchQueue.main.async { [weak self, token = incarnation] in
            guard let self, self.incarnation == token else { return }
            self.scrollEventQueued = false
            self.sendScrollEvent()
        }
    }

    /// A window point in this node's own coordinates — through the surface's
    /// placement when this node is under a placed child (LLP 1014 D5), else
    /// UIKit's own conversion.
    package func local(_ windowPoint: CGPoint) -> CGPoint {
        guard let placed = placedAncestor, let h = placed.placement, let inv = NodeView.invert(h),
              let overlay = placed.superview, let canvas = overlay.canvasOverlayOwner else {
            return convert(windowPoint, from: nil)
        }
        // The canvas reached the same way (a placement above it included),
        // then the child's own points, then down to this node.
        let inChild = NodeView.map(inv, canvas.local(windowPoint))
        return convert(inChild, from: placed)
    }

    /// Hit-testing through the surface's placements (LLP 1014 D5): a canvas
    /// whose children are placed maps the point through each child's
    /// inverse, topmost first — straight from the canvas to the child,
    /// skipping the box UIKit would test. A placed child is only where the
    /// surface put it, never at its kernel frame: the rest of the overlay
    /// (children the surface left in place) is tested in UIKit's order
    /// without them, and then the canvas itself is the hit. (`point` is in
    /// this view's own coordinates — UIKit's convention, not AppKit's.)
    package override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        if super.point(inside: point, with: event) { return true }
        return svgOverflowHits(point)
    }

    package override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        // A true leaf cannot hit beyond its bounds; flat children and unclipped SVG scenes can overflow.
        if !bounds.contains(point), heldSubviews.isEmpty,
           presenter?.flats.holdsLeaves(id) != true, layoutHits == nil, !hitBounds.contains(point),
           !(kind == "svg" && hasSvgScene) { return nil }
        // UIKit's conversion already carries a box in space through its
        // plane (LLP 1077 D8); a hidden back face is the host's to refuse.
        if placedAncestor?.placementHidden == true || hidesBack() || presenter?.navigation.searchCovers(self) == true { return nil }
        if isSingularTransformLayer { return nil }
        if let clip = presentedClipPath, !clip.contains(point, using: clipRule) { return nil }
        if !fragmentHit(point) { return nil }
        if props["swipeIndicator"] == "true" { return nil }
        if isSurfaceControl, !inert, !isHidden, !cssVisibilityHidden, isUserInteractionEnabled, hitBounds.contains(point) { return self }
        // A touch landing on a native swipe row: its cell mounts now, before
        // UIKit gathers the touch's recognizers, so the cell's swipe sees it.
        if event?.type == .touches, props["swipeContent"] != nil, !isHidden, isUserInteractionEnabled, ownBox.contains(point) {
            presenter?.swipeActions.touch(self)
        }
        // UIKit's default rejects a view when alpha is near zero. CSS opacity
        // changes painting, not hit participation, so walk the ordinary
        // subtree ourselves without consulting alpha.
        func ordinary() -> UIView? {
            guard !isHidden, isUserInteractionEnabled else { return nil }
            // CSS visible overflow remains hit-testable. A row in a horizontal
            // scroll can paint children beyond its own width; rejecting the
            // parent box first made those visible choices impossible to tap.
            // A scroller's scroll view drawn past its box, into the page's bands or by reach, takes
            // touches there too (LLP 1130 D3, LLP 1123 D13).
            let outset = scrollView == nil ? .zero : scrollOutset
            let box = surface?.frame ?? ownBox
            let outsideX = point.x < box.minX - outset.left || point.x > box.maxX + outset.right
            let outsideY = point.y < box.minY - outset.top || point.y > box.maxY + outset.bottom
            if Self.regionBars > 0, (outsideX || outsideY), let hit = hitRegionBars(at: point, with: event) { return hit }
            if outsideX && (style["overflow_x"]?.string ?? "visible") != "visible" { return nil }
            if outsideY && (style["overflow_y"]?.string ?? "visible") != "visible" { return nil }
            let svgHits = kind == "svg" && presenter?.svg?.hits(id, at: point) == true
            let inlineHits = inlineRunShows(at: point)
            let passesThrough = (style["pointer_events"]?.string == "none" && !svgHits && !inlineHits)
                || (cssVisibilityHidden && !inlineHits && !svgHits)
            if reachesChildren(at: point), let hit = NodeView.hitChildren(in: self, at: point, with: event, visit: { child in
                if child === (self.glassSlot ?? self.materialView), Materials.glass(self.materialKind) || self.blurHostsChildren, let contentView = self.materialView?.contentView {
                    // The effect's UIKit bounds check must not hide authored
                    // children in CSS visible overflow. They remain descendants
                    // of the effect, so its recognizers still see their touches.
                    if let hit = NodeView.hitChildren(in: contentView, at: self.convert(point, to: contentView), with: event) { return hit }
                }
                // Under `pointer-events: none` this box's own platform views
                // (a native module's, paint F9) are not targets either. The
                // view holding its children (a clip that leaves its shadow
                // outside, a scroller) is not one, but leads to them, unless
                // hidden or refusing input: an `auto` descendant is still a target.
                if passesThrough, !(child is NodeView) {
                    let holder = child === self.scrollportHolder ? child : self.container
                    guard holder !== self, holder === child || holder.isDescendant(of: child) else { return nil }
                    let chain = sequence(first: holder, next: { $0 === child ? nil : $0.superview })
                    guard !chain.contains(where: { $0.isHidden || !$0.isUserInteractionEnabled }) else { return nil }
                    // A scroller's children only inside its padding edge, as its own walk admits them
                    if let sv = child as? ScrollView, !sv.reachesContent(at: self.convert(point, to: sv)) { return nil }
                    return NodeView.hitChildren(in: holder, at: self.convert(point, to: holder), with: event, visit: {
                        ($0 as? NodeView)?.hitTest(self.convert(point, to: $0), with: event)
                    })
                }
                return child.hitTest(self.convert(point, to: child), with: event)
            }) { return hit }
            // CSS `pointer-events: none` (inherited): the box is never the
            // target, so a touch goes to what is under it — a header's blur
            // over a list must not stop the list scrolling. A descendant
            // that sets `auto` again is still a target.
            if passesThrough || passesHit { return nil }
            guard hitBounds.contains(point) || svgHits else { return nil }
            if kind == "native", presenter?.session?.natives.declined(self, at: point, with: event) == true { return nil }
            if event?.type == .touches, isParagraph {
                touchedText()
                #if os(iOS)
                if let surface = presenter?.textSelection.surface(for: self) { return surface }
                #endif
            } // selectable text takes its interaction for this touch
            // Interactive glass (a pressable glass box) answers a finger
            // itself, swelling and lighting under it, only for touches that
            // reach its effect view. Its content view is the target; the
            // touch climbs the responder chain to this node, whose press is unchanged.
            if event?.type == .touches, materialInteractive, Materials.glass(materialKind),
               let contentView = materialView?.contentView {
                return contentView
            }
            return self
        }
        guard let overlay else { return ordinary() }
        let placed = overlay.subviews.compactMap { $0 as? NodeView }.filter { $0.placement != nil || $0.placementHidden }
        guard !placed.isEmpty else { return ordinary() }
        if clipsOneAxis, !oneAxisClipContains(point) { return ordinary() }
        guard !isHidden, isUserInteractionEnabled, hitBounds.contains(point) || clipsOneAxis && oneAxisClipContains(point) else { return nil }
        // Ordinary HUD paints above the captured children, so it hits first.
        let inOverlay = overlay.convert(point, from: self)
        for child in NodeView.hitOrder(overlay.subviews) where (child as? NodeView)?.placement == nil && (child as? NodeView)?.placementHidden != true {
            if let hit = child.hitTest(child.convert(inOverlay, from: overlay), with: event) { return hit }
        }
        // Nearest first: what is seen on top is what a tap reaches.
        for child in placed.reversed().sorted(by: { ($0.placement?[9] ?? 0) > ($1.placement?[9] ?? 0) }) {
            guard let h = child.placement, let inv = NodeView.invert(h) else { continue }
            let p = NodeView.map(inv, point)
            guard child.bounds.contains(p) else { continue }
            if let hit = child.hitTest(p, with: event) { return hit }
        }
        // Missed by every child: the canvas itself, unless it lets the
        // touch through (`pointer-events: none`, as `ordinary` says).
        return !hitBounds.contains(point) || style["pointer_events"]?.string == "none" || cssVisibilityHidden ? nil : self
    }

    /// The box on screen, through the placement of the placed child this
    /// node is (or is under), for assistive technology — the same box the
    /// agent's `layout` reports.
    package override var accessibilityFrame: CGRect {
        get {
            if placedAncestor?.placementHidden == true { return .zero }
            guard placedAncestor?.placement != nil, let window else {
                // A box that does not scroll keeps its laid-out frame however far it reaches (LLP 1123 D13)
                guard laidOutBox != bounds, let window else { return super.accessibilityFrame }
                return UIAccessibility.convertToScreenCoordinates(convert(laidOutBox, to: window), in: window)
            }
            return UIAccessibility.convertToScreenCoordinates(drawnRect(laidOutBox, in: window), in: window)
        }
        set { super.accessibilityFrame = newValue }
    }

    // Resolve the same light-dark() wire value as the shared paragraph builder.
    // @ref LLP 1034 D1/D2
    package var drawsDark: Bool { traitCollection.userInterfaceStyle == .dark }
    package func channels(_ key: String, dark: Bool? = nil) -> [Double]? {
        style[key].flatMap { $0.channels(dark: dark ?? drawsDark, contrast: drawsHighContrast, elevated: drawsElevated, tint: ownTint(for: $0)) }
    }
    func textChannels(_ key: String, dark: Bool? = nil) -> [Double]? { style[key].flatMap { $0.textChannels(dark: dark ?? drawsDark, contrast: drawsHighContrast, elevated: drawsElevated, tint: ownTint(for: $0)) } }
    package func color(_ key: String, _ fallback: UIColor) -> UIColor { cgColor(key).map { UIColor(cgColor: $0) } ?? fallback }
    /// CSS `::placeholder { color }` (LLP 1104 D3); nil, the platform's.
    package var placeholderColor: UIColor? { uiColor("placeholder_color") }
    package func cgColor(_ key: String, dark: Bool? = nil) -> CGColor? { style[key].flatMap { $0.cgColor(dark: dark ?? drawsDark, contrast: drawsHighContrast, elevated: drawsElevated, tint: ownTint(for: $0)) } }
    package func number(_ key: String, _ fallback: CGFloat = 0) -> CGFloat {
        if let n = style[key]?.number { return CGFloat(n) }
        return fallback
    }

    package func applyPlaceholder(_ f: UITextField) {
        let text = props["placeholder"] ?? ""
        let font = f.font ?? UIFont.systemFont(ofSize: 17)
        if text.isEmpty {
            f.attributedPlaceholder = nil
            f.placeholder = nil
            return
        }
        // UIKit's placeholder colour, which follows Increase Contrast: on a
        // native field (D3), and on a bare one whose `color` is not its own
        // (LLP 1115 §2, "inherited is unsaid": a grouped list's row gives
        // its field the label colour). A bare field that writes its own
        // colour mutes that ink.
        // An authored `::placeholder` colour wins, its alpha its own (LLP 1104 D3).
        let ink = placeholderColor ?? (isNativeTextControl || ownColor("text_color") == nil ? ThemeRoles.color("placeholder", in: self, or: UIColor.placeholderText) : (f.textColor ?? SystemColor.canvasText).withAlphaComponent(0.30))
        var attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: ink]
        attrs.merge(fieldDecorationAttributes(currentColor: ink)) { _, next in next }
        f.attributedPlaceholder = NSAttributedString(string: text, attributes: attrs)
    }

    /// `hasLayoutBox`'s cache (LayoutBox.swift).
    package static var scrollLayoutEpoch: UInt64 = 0
    package var scrollLayoutSeen: UInt64?
    package var scrollLayoutBox = true
    #if DEBUG
    static var scrollLayoutWalksForTests = 0
    #endif

    var kernelContentBox: CGRect?
    /// The padding layout resolved and sent with `kernelContentBox`: top,
    /// right, bottom, left (`nil` on a native button's unsaid side).
    package var kernelPadding: [CGFloat?]?
    var pendingScrollLeft: Double? {
        get { extras?.pendingScrollLeft }
        set { if newValue != nil || extras != nil { more.pendingScrollLeft = newValue; more.pendingScrollTransfer = false }; presenter?.pendingScrolls.insert(id) }
    }
    var pendingScrollTop: Double? {
        get { extras?.pendingScrollTop }
        set { if newValue != nil || extras != nil { more.pendingScrollTop = newValue; more.pendingScrollTransfer = false }; presenter?.pendingScrolls.insert(id) }
    }
    /// CSS `filter` (LLP 1055.000 D14), as a picture or the layer's own effect.
    package private(set) var boxFilter: (any BoxFilterEffect)?
    var hasBoxFilter: Bool { boxFilter != nil }
    func applyFilter() {
        // A node with no `filter` and none before makes no `BoxFilter` (three
        // layers) to learn so: every styled node passes through here.
        guard boxFilter != nil || style["filter"] != nil else { return }
        defer { refreshPressOpacity() }
        guard let f = boxFilter ?? BoxFilterLink.make?() else { return }
        if f.set(style["filter"]) {
            boxFilter = f
            if hasOwnBoxShadow { applyBoxLayer() }
            presenter?.boxFilters?.add(self) { [weak self] in self?.renderFilter(fresh: $0) }
            // Before the picture is drawn, which paints them as it draws them: no extension shows beneath a filter (LLP 1123 D13)
            Self.extensionsUnder(self, in: presenter)
            redrawFilter()
        } else if let f = boxFilter {
            f.remove()
            boxFilter = nil
            presenter?.boxFilters?.remove(self)
            Self.extensionsUnder(self, in: presenter)
            applyBoxMask()
            presenter?.afterBatch { [weak self] in self?.filterPublished() }
        }
    }

    /// In a batch, the picture is drawn once as it ends, with the whole batch in it.
    private func redrawFilter() {
        if presenter?.applying == true { presenter?.boxFilters?.touched(self) } else { renderFilter() }
    }
    func renderFilter(fresh: Bool = true) {
        defer { overflowClipGeometryChanged() }
        guard let f = boxFilter else { return }
        guard superview != nil else { f.remove(); return }
        setPaintPosition(paintZPosition)
        let shown = window.map { convert(bounds, to: $0).intersects($0.bounds) } ?? true
        // A placed canvas child's picture is drawn from the box as asked, and shows only through its surface.
        let render = { f.render(self.layer, clip: self.resolvedClipMask(), scale: self.window?.screen.scale ?? self.traitCollection.displayScale, dark: self.drawsDark,
                                node: self.id, fresh: fresh, shown: shown) { [weak self] in if let self { self.overflowClipGeometryChanged(); self.presenter?.boxFilters?.landed(self); self.filterPublished() } } }
        let before = f.picture.sublayers?.first?.contents as AnyObject?
        let draw = { if let box = self.layer as? NodeLayer, box.drawnElsewhere { box.asAsked(render); f.picture.isHidden = true } else { render() } }
        // The filter's input raises the box's opacity and puts it back: no author's change (`passing`).
        if let box = layer as? NodeLayer { box.passing(draw) } else { draw() }
        if f.picture.sublayers?.first?.contents as AnyObject? !== before { filterPublished() }
    }

    /// A native container comes or goes under the same authored parent
    /// (`GlassGroups.moving`, boot navigation): no authored reparenting.
    package static var containerMoves = 0
    package override func willMove(toSuperview newSuperview: UIView?) {
        coverWillMove(to: newSuperview)
        super.willMove(toSuperview: newSuperview)
        if superview != nil, hasDecoratedInFlowAncestor { leftDecoratedAncestor = true }
    }
    package override func didMoveToSuperview() {
        Self.scrollLayoutEpoch &+= 1; textStyleEpoch &+= 1; presenter?.menus.kept.syncOwed = true
        presenter?.session?.rasters?.destinationsChanged(under: self)
        if Self.containerMoves == 0 { pressEpoch &+= 1; cancelPressContact(reparenting: true); presenter?.unshown(self) } // a new parent: shown elsewhere
        super.didMoveToSuperview()
        coverDidMoveToSuperview()
        if superview != nil { presenter?.session?.natives.retryWaitingScreens(in: self) }
        Self.textRasterAncestryChanged(self)
        Self.extensionsUnder(self, in: presenter)
        ScrollMembership.epoch &+= 1
        overflowClipGeometryChanged()
        Self.textGeometry &+= 1
        paintOrderMoved()
        if superview == nil { boxFilter?.remove() } else if boxFilter != nil { redrawFilter() }
        // A box styled before it joined its parent learns its material now.
        if superview != nil { syncVibrancy(); refreshMovedFieldDecorations() }
        if superview != nil, style["color_scheme"] != nil || overrideUserInterfaceStyle != .unspecified { settleColorScheme() }
    }
    func applyStyle(_ s: NodeStyle) {
        defer { presenter?.noteOwedText(self) }
        defer { video?.update(); layoutContent(); applyCssVisibility() }
        let origin = style["transform_origin"]
        let old = style
        if skipUnchangedStyle(s) { return }
        styleApplied = true; boxLayerDisplayed = false
        style = s
        #if os(iOS) || os(tvOS)
        // A scroller's rows are among the writer's inputs: new ones write it again with the batch's others (LLP 1123 D14)
        if extras?.scrollTerms != nil, scrollView != nil, ScrollInsetsIOS.Rows(style: old) != ScrollInsetsIOS.Rows(style: s) {
            presenter?.owners.write(id)
        }
        #endif
        if kind == "image", old["image_rendering"] != s["image_rendering"] { presenter?.session?.rasters?.resized(self) }
        if old["display"] != s["display"] || old["visibility"] != s["visibility"] { isHidden = hostHidden }
        if old["display"] != s["display"] { presenter?.session?.rasters?.destinationsChanged(under: self) }
        if old["zoom"] != s["zoom"], kind == "iframe" { updateEmbedded() } // the guest's page zoom (LLP 1020.002 D6)
        if old["color_scheme"] != s["color_scheme"] { applyColorScheme() }
        applyTint(from: old)
        if kind == "image" || hasSymbol { updateSymbol() }
        syncDynamicRange(from: old)
        if s["clip_path"] != nil || clipPath != nil {
            (clipPath, clipRule) = (ClipPath.path(s["clip_path"], size: laidOutBox.size), ClipPath.rule(s["clip_path"]))
        }
        applyBoxMask()
        applyFilter()
        syncMaterial()
        syncVibrancy()
        presenter?.accent.restyled(self)
        syncScroll()
        coverStyleChanged(from: old, to: s)
        applyAffordances()
        if textArea != nil { styleTextArea() }
        if field != nil { applyFieldStyle() }
        if focusRing != nil || focusVisible || pressPaint.focusShown || holds("focus-visible"),
           old["appearance"] != s["appearance"] || old["outline_style"] != s["outline_style"] || old["outline_width"] != s["outline_width"] || old["outline_color"] != s["outline_color"] || old["outline_offset"] != s["outline_offset"] || old["text_color"] != s["text_color"]
           || old["accent_color"] != s["accent_color"] || old["tint_adjustment"] != s["tint_adjustment"]
           || BorderPaint.cornersChanged(from: old, to: s) {
            updateFocusRing() // LLP 1104 D6, LLP 1121 D8
        }
        if s["transform_origin"] != origin || s["transform_box"] != old["transform_box"] || s["transform"] != old["transform"] { applyTransform() }
        applySpace(changedFrom: old)
        decorationChanged(from: old)
        setNeedsDisplay()
    }

    /// Scrolling and clipping come from the effective overflow the host
    /// wrote in, not from the node's kind, except that a text control's
    /// editor scrolls itself (`isTextControl`): `scroll` on an axis makes a
    /// scroll container that scrolls that axis; `hidden` clips.
    /// Whether the style clips the children (`overflow: hidden` or `clip`); a waiting
    /// scroll clips as its scroll view would. Without a clip box, it is the
    /// layer's `masksToBounds`, except on a scroller drawn into a band (`clipsItself`).
    package var overflowClips: Bool { (overflowFlags & 2) != 0 || scrollDormant }

    func syncScroll() {
        let sx = (overflowFlags & 4) != 0, sy = (overflowFlags & 8) != 0
        let scrolls = kind != "text" && !isTextControl && (sx || sy)
        if scrolls { syncClipBox(false) }
        if extras?.scrollportHolder != nil { ScrollportBars.raise(in: self) }
        if scrolls && scroll == nil && !scrollWaits && !groupedOwner {
            if reach != .zero { setReach(.zero) } // the box's own reach, or a native list's, goes as the scroll view comes
            let sv = ScrollView(frame: scrollFrame)
            sv.holdChildren()
            sv.backgroundColor = .clear
            sv.contentInsetAdjustmentBehavior = .never
            sv.delegate = self
            #if os(iOS)
            // A status-bar tap scrolls only where one scroll view has `scrollsToTop`: `syncScrollsToTop` turns it on
            // for its choice, and one made outside that pass (by a touch, or in a row fill) stays out of the way
            sv.scrollsToTop = false
            #endif
            // Placed by its box and its reach as one value (`scrollFrame`; LLP 1123, the insets model's "Frames"), never by
            // its box alone
            sv.autoresizingMask = []
            // The boxes the base container holds (a glass group keeps its own), taken before `scroll` names the scroller
            let children = NodeView.structural(baseContainer.subviews)
            GlassGroups.moving(in: self) {
                // In the window first, as `syncClipBox` says, and before it is the node's scroll view, which
                // `didMoveToWindow` writes for
                addSubview(sv); scroll = sv; ScrollportBars.raise(in: self); presenter?.fixedOverlay.raise(in: self)
                for child in children { sv.content?.addSubview(child) }
            }
            applyScrollEdge(sv) // a scroll view made when first needed (`needScroll`) has no restyle to give it its edge effects
            forgetReach()
            // It reaches and is inset by the terms the node kept, as the old backend was, before the kernel sends new ones:
            // it entered the window before it was the node's scroll view, which `didMoveToWindow` writes for
            writeKeptTerms()
            scrollWritten = nil
            updateRefresh()
            presenter?.scrollBackendChanged(self)
        }
        if !scrolls || groupedOwner, let sv = scroll {
            if scrollView === sv { afterScrollAnimation = nil; authoredScrollAnimating = false }
            // Read before `scroll = nil` drops `scrollView`, which `registersEdge` matches against UIKit's
            // `contentScrollView(for:)`.
            let ownedEdge = presenter?.registersEdge(self) == true
            if groupedOwner { retainScrollPosition(from: sv) }
            presenter?.pinnedRoom.forget(sv, node: self)
            dropZoom()
            KeyboardDrag.bind(sv, to: nil) // no longer the node's scroller
            ScrollInsetsIOS.release(sv) // the writer lets it go with the node (LLP 1123 D14)
            // Neither axis scrolls any more: the children come back out.
            let children = NodeView.structural(baseContainer.subviews)
            scroll = nil; sv.snap = ScrollSnap.State()
            let target = container
            GlassGroups.moving(in: self) {
                for child in children { target.addSubview(child) }
                if presenter?.navigation.container === self { presenter?.navigation.fitOwner() }
                sv.removeFromSuperview()
            }
            presenter?.fixedOverlay.raise(in: self)
            forgetReach()
            if extras?.nativeScrollView == nil { presenter?.scrollBackendChanged(self, registeredEdge: ownedEdge) }
        }
        if let sv = scroll { sv.scrollsX = sx; sv.scrollsY = sy }
        // Indicators and deceleration are the app's once a hatch sets them (LLP 1075.003 §3.5).
        if let sv = scrollView {
            let snap = snapDeceleration == .fast
            let indicators = (style["scrollbar_width"]?.string ?? "auto") != "none"
            let scrollKey: UInt8 = (snap ? 1 : 0) | (sx ? 2 : 0) | (sy ? 4 : 0) | (indicators ? 8 : 0)
            if scrollWritten != scrollKey {
                scrollWritten = scrollKey
                sv.decelerationRate = snap ? .fast : .normal
                sv.showsHorizontalScrollIndicator = sx && indicators
                sv.showsVerticalScrollIndicator = sy && indicators
            }
            bindKeyboardDismissal()
        }
        if scroll != nil { if presenter?.applying == true { presenter?.scrollFitOwed.insert(id) } else { fitScroll() } }
        syncShadowClip()
        if scroll != nil { syncScrollCorner() }
        if materialView != nil, scroll == nil { rehomeMaterialChildren() }
        if glassGroupView != nil || storedProps["glassGroup"] != nil { syncGlassGroup() }
        settleVibrancy()
        if columnRecord?.columns.isEmpty == false { layoutColumnRules() }
    }

    var scrollWaits: Bool { swipeOwner && !scrollNeeded && !handlers.contains("scroll") && !handlers.contains("scrollend") }
    /// The node's overflow scrolls, and its scroll view is still waiting.
    package var scrollDormant: Bool { !groupedOwner && !isTextControl && scrollView == nil && (overflowFlags & 12) != 0 }

    package func needScroll() {
        guard scrollDormant else { return }
        scrollNeeded = true
        syncScroll()
    }

    // Giving the route's bottom cover to its scroller can extend the frame under
    // the bar. With automatic adjustment off, only the safe area changes.
    package override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        guard scrollView?.contentInsetAdjustmentBehavior == .never,
              let route = ViewPresentation.controllers(for: self, layout: true).lazy.compactMap({ $0 as? any RouteSurface }).first,
              route.edgeScroll === self else { return }
        SafeAreaSteps.react(self) { [weak route] in route?.hosting?.coversChanged() }
    }

    /// Its parts move with its frame: in an animation UIKit has open only if the last frame showed it (`Presenter.moveOrPlace`).
    package override func layoutSubviews() {
        HostPhases.shared.count(.nodeLayouts)
        if Presenter.animationMayBeOpen, let presenter { presenter.moveOrPlace(self, layOutParts) } else { layOutParts() }
        settleAlone()
    }
    private func layOutParts() {
        refreshPressTranslation()
        if focusRing != nil || authoredFocusOutline { updateFocusRing() }
        if let s = presenter?.session, s.firstLayoutMs == nil { s.firstLayoutMs = ExactEnv.wall() }
        super.layoutSubviews()
        if materialView != nil { applyMaterialRadius(); syncScrollCorner() } // its corners, at its size
        if style["mask_image"] != nil || clipPath != nil || materialView != nil || hasBoxFilter || ownMask != nil || BoxMaskState.existing(self) != nil
            || style["corner_shape"] != nil
            || ((clipsToBounds || clipBox != nil || materialClipsContent) && (style["border_radius"] != nil || style["border_radius_top_left"] != nil || style["border_radius_top_right"] != nil || style["border_radius_bottom_right"] != nil || style["border_radius_bottom_left"] != nil)) {
            syncEllipticalClip()
        }
        if style["perspective"] != nil { applyPerspective() }
        if kind == "image" { if flightLook == nil { presenter?.session?.rasters?.resized(self) }; if raster != nil { applyImageLayer() } }
        presenter?.collections.changed(id)
        presenter?.transformGeometry.changed()
        presenter?.videoVisibility?.changed()
        layoutField()
        video?.layout()
        if kind == "native" { presenter?.session?.natives.laidOut(self) }
        layoutTextArea()
        layoutSymbol()
        layoutContent()
    }

    /// The reduced radii; the layer fast path additionally requires circles.
    package func cornerSizes(in rect: CGRect, inset: CGFloat = 0) -> [CGSize] {
        BorderPaint.reduced(BorderPaint.radii(style, in: rect, inset: inset), in: rect)
    }
    package func cornerRadii(in rect: CGRect, inset: CGFloat = 0) -> [CGFloat] {
        cornerSizes(in: rect, inset: inset).map { $0.width }
    }
    func roundedPath(in rect: CGRect, inset: CGFloat = 0) -> UIBezierPath {
        UIBezierPath(cgPath: BorderPaint.roundedRect(rect, cornerSizes(in: rect, inset: inset), shape: CornerShape(style["corner_shape"])))
    }

    package override func draw(_ rect: CGRect) {
        drewFallbackText = false
        repaintThrough(); syncDrawnRange()
        guard let ctx = UIGraphicsGetCurrentContext() else { return }
        // The first pixel is on its way: the GPU module may load now (LLP
        // 1009 D4), on the next turn (LLP 1014's readback fixture found a
        // batch's own attempt too early).
        if presenter?.views[id] === self { firstDraw?.drawn() }
        let box = ownBox
        let path = roundedPath(in: box)
        let uniform = number("border_width")
        // A box Core Animation can say is the layer's (`applyBoxLayer`);
        // the background within its `background-clip` (LLP 1077 D6).
        paintBackground(ctx, border: path.cgPath, color: boxDrawn && !cssVisibilityHidden && presenter?.segments.control(of: id) == nil)
        if boxDrawn, !cssVisibilityHidden {
            // Sides that differ in colour or width, or a radius the layer
            // cannot say: each side in its colour, joined as the web joins
            // them (`BorderPaint`).
            let widths = ["top", "right", "bottom", "left"].map { devicePixels(number("border_width_" + $0, uniform)) }
            let top = color("border_color_top", .clear)
            let colors = ["top", "right", "bottom", "left"].map { color("border_color_" + $0, top).cgColor }
            let radii = BorderPaint.radii(style, in: box)
            let styles = ["top", "right", "bottom", "left"].map { style["border_style_" + $0]?.string ?? "solid" }
            BorderPaint.paint(ctx, box: box, widths: widths, colors: colors, radii: radii, styles: styles, shape: CornerShape(style["corner_shape"]))
        }
        if !cssVisibilityHidden, Capture.drawsCanvases, kind == "canvas", let picture = canvases?.picture(of: self) {
            // A canvas nested under a canvas painted through its surface: its
            // picture composites over the node's own drawn box, matching the
            // Metal view's display order (LLP 1014).
            ctx.saveGState()
            clipToClipBox(ctx)
            UIImage(cgImage: picture).draw(in: laidOutBox)
            ctx.restoreGState()
        }
        // The pixels are drawn only where no layer shows them, or where a capture draws a pixelated image's samples
        let drawsImage = imageLayer == nil || (flightLook == nil && Capture.capturing && ImageLink.pixelated?.owns(imageLayer) == true)
        if !cssVisibilityHidden, kind == "image", !hasSymbol, drawsImage, let bitmap = raster?.image {
            // CSS object-fit over the content box (the frame inside border
            // and padding), clipped to the content edge's curve: `fill`
            // stretches, `contain`/`cover` keep the ratio, `none` is the
            // natural size, `scale-down` the smaller of none and contain;
            // an unknown value is the initial `fill`.
            let fit = style["object_fit"]?.string ?? "fill"
            let content = flightLook?.contentClip ?? drawnContentBox()
            let rect = flightLook?.image ?? RasterGeometry.rect(natural: bitmap.naturalSize, content: content, fit: fit, position: style["object_position"]?.array)
            ctx.saveGState()
            path.addClip()
            clipToContentEdge(ctx, content)
            ctx.translateBy(x: rect.minX, y: rect.maxY)
            ctx.scaleBy(x: 1, y: -1)
            RasterGeometry.draw(ctx, ImageLink.animated?.frame(for: self) ?? bitmap.image, in: CGRect(origin: .zero, size: rect.size), tint: channels("tint_color").map { TextEngine.color($0).cgColor }, rendering: style["image_rendering"]?.string)
            ctx.restoreGState()
        }
        if isParagraph, rollsNumerals {
            if overflowClips && clipBox != nil { ctx.saveGState(); path.addClip() }
            showNumerals(ctx)
            if overflowClips && clipBox != nil { ctx.restoreGState() }
        } else if isParagraph {
            NumeralLink.installed?.hide(self)
            if canRasterText {
                presenter?.textRasters.ensure(self, urgent: presenter?.textIsVisible(self) == true)
            } else if !textRasterFailed { dropTextRaster() }
            // Without a raster this bitmap is the paragraph's only paint, and
            // nothing redisplays a row the lead drew off-screen when it
            // scrolls in: draw it now, visible or not.
            if textRaster == nil && (!canRasterText || Capture.capturing || presenter?.textIsVisible(self) == true) {
                let post = Presenter.signpostLog.signpostsEnabled ? Presenter.signposts.beginInterval("text-draw") : nil
                let phase = HostPhases.shared.begin(.text)
                defer {
                    if let post { Presenter.signposts.endInterval("text-draw", post) }
                    HostPhases.shared.end(phase)
                }
                let spec = paragraphSpec()
                if let paragraph = paragraphLayout() {
                    drewFallbackText = true
                    if overflowClips && clipBox != nil { ctx.saveGState(); path.addClip() }
                    eachFragment(ctx) { box, at, lines in
                        drawParagraph(ctx, paragraph: paragraph, spec: spec, in: box, dirty: rect.offsetBy(dx: -at.x, dy: -at.y), lines: lines)
                    }
                    if overflowClips && clipBox != nil { ctx.restoreGState() }
                }
            }
        }
        if !cssVisibilityHidden, Capture.capturing, let picture = Capture.web[id] {
            // A capture that populated an arm snapshot draws that one WebKit
            // source at the node's hierarchy position (@ref LLP 1020 D4).
            ctx.saveGState()
            clipToClipBox(ctx)
            picture.draw(in: ownBox)
            ctx.restoreGState()
        }
    }

}
#endif
