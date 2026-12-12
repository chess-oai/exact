// @ref LLP 1035.001 D10 — standard tab semantics project to the platform's
// segmented control, or — when every tab is a symbol over its label, which is
// a tab bar item's own shape — to a tab bar (LLP 1059). Contract remains the
// state owner; UIKit owns the control. Layout stays authored: the control
// fills the tablist's box and reports its native minimum height to layout.
// @ref LLP 1116.004 D5.2 — a radio group of radios (a value chosen from a
// few) is the same segmented control, its selection `aria-checked`.
#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

private final class ExactSegmentedControl: LabelledSegmentedControl {
    let ownerID: UInt32
    /// Each image segment's: what it shows, its size and label, and the
    /// image its picture was drawn from (a symbol's `faceImage`).
    var icons: [Int: (source: AnyObject, size: CGSize, label: String, drawn: UIImage?, configuration: UIImage.SymbolConfiguration?)] = [:]
    /// Its svg-only icons' paths drawn again at the body size its traits now
    /// give (a text size change); nothing else is touched (stage 9 A2).
    func redrawPaths() {
        let points = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traitCollection).pointSize
        for (index, icon) in icons {
            guard let name = icon.source as? String, FaceSymbol.isCustom(name), icon.size.width != points,
                  let image = FaceSymbol.image(name, points: points) else { continue }
            image.accessibilityLabel = icon.label
            setImage(image, forSegmentAt: index)
            icons[index] = (icon.source, CGSize(width: points, height: points), icon.label, image, image.symbolConfiguration)
        }
    }
    /// The selection last reported or applied. A finger moves the selection
    /// before the change is reported (on iOS 26 after the lift, as the
    /// selection settles); until then the control keeps the newer choice.
    var settled = UISegmentedControl.noSegment
    /// Whether the control holds a choice it has not reported: a finger is on it or its selection is not `settled`.
    var pending: Bool { isTracking || selectedSegmentIndex != settled }
    var onDirty: (() -> Void)?
    init(ownerID: UInt32) {
        self.ownerID = ownerID
        super.init(items: [])
    }
    override func tintColorDidChange() {
        super.tintColorDidChange()
        onDirty?()
    }
    override func didMoveToWindow() {
        super.didMoveToWindow()
        onDirty?()
        #if DEBUG
        if window != nil {
            assert(autoresizingMask.isEmpty, "ExactSegmentedControl must not set autoresizingMask (bypasses moveOrPlace unanimated placement)")
        }
        #endif
    }
    required init?(coder: NSCoder) { nil }
}

private final class ExactTabBar: UITabBar {
    let ownerID: UInt32
    var onMeasure: (() -> Void)?
    var onDirty: (() -> Void)?
    private var room: CGFloat = 0
    override func layoutSubviews() {
        super.layoutSubviews()
        // UIKit sizes a tab button's label in the room the bar has when it first lays the
        // button out (its height less its bottom inset), and again only for a new appearance
        // or new traits, so a bar laid out before its box took its measured height kept its
        // labels cut short. When the room grows, a new appearance has them sized again, a turn
        // later: an appearance set during this layout sized them in the old room.
        let room = bounds.height - safeAreaInsets.bottom
        if room > self.room { DispatchQueue.main.async { [weak self] in if let self { standardAppearance = standardAppearance.copy() } } }
        self.room = room
        onMeasure?()
    }
    init(ownerID: UInt32) {
        self.ownerID = ownerID
        super.init(frame: .zero)
    }
    override func tintColorDidChange() {
        super.tintColorDidChange()
        onDirty?()
    }
    override func didMoveToWindow() {
        super.didMoveToWindow()
        onDirty?()
        #if DEBUG
        if window != nil {
            assert(!(items?.isEmpty ?? true), "ExactTabBar entered a window before its items were populated")
        }
        #endif
    }
    required init?(coder: NSCoder) { nil }
}

/// A tab bar item that remembers the symbol it was made with.
private final class TabBarItem: UITabBarItem { var made = "" }
private extension ExactTabBar {
    /// Its items' svg-only icon paths drawn again at the size its idiom and
    /// size class now give (`FaceSymbol.tabBarPoints`); nothing else is touched.
    func redrawPaths() {
        let points = FaceSymbol.tabBarPoints(traitCollection)
        for case let item as TabBarItem in items ?? [] {
            guard let bar = item.made.firstIndex(of: "|"), let was = Double(item.made[..<bar]), CGFloat(was) != points else { continue }
            let symbol = String(item.made[item.made.index(after: bar)...])
            guard FaceSymbol.isCustom(symbol) else { continue }
            item.image = FaceSymbol.image(symbol, points: points)
            item.made = "\(points)|\(symbol)"
        }
    }
}
private extension UITabBarItem { var madeWith: String? { (self as? TabBarItem)?.made } }

/// A tab a tab bar item can show: one symbol and one label, nothing else.
private struct TabBarFace: Equatable {
    let symbol: String
    let title: String
    /// Its accessible name: the tab's `aria-label`, else its words as they are spoken, else its
    /// title; a tab with no face is named by its `segmentName`.
    let label: String
    /// The selected item's colour when the author gave one; nil leaves the
    /// bar UIKit's tint (LLP 1115 D4).
    let tint: UIColor?

    /// `tab`'s face, which the kernel found a symbol over its words (`NodeArena::apple_group`); its words alone
    /// where its views say otherwise.
    static func of(_ tab: NodeView) -> TabBarFace {
        TabBarFace(tab) ?? TabBarFace(symbol: "", title: tab.drawnName(staying: true), label: tab.segmentName, tint: nil)
    }

    private init(symbol: String, title: String, label: String, tint: UIColor?) {
        (self.symbol, self.title, self.label, self.tint) = (symbol, title, label, tint)
    }

    init?(_ tab: NodeView) {
        // A native tab's face, from the kernel; its tint its accent
        // (LLP 1069.011.000 D4).
        if tab.isNativeButton {
            guard let face = tab.face, face.fits, let symbol = face.symbol, let title = face.title else { return nil }
            self.symbol = symbol
            self.title = title
            label = tab.authoredLabel ?? face.accessibleTitle ?? ""
            tint = tab.ownTintColor("accent_color")
            return
        }
        let children = tab.stayingChildNodes
        guard children.count == 2,
              let image = children.first(where: { $0.kind == "image" }),
              image.props["imageSource"]?.hasPrefix("symbol:") == true,
              let paragraph = children.first(where: { $0 !== image }), paragraph.isParagraph else { return nil }
        let title = paragraph.drawnContent
        guard !title.isEmpty else { return nil }
        let spoken = paragraph.spokenContent
        self.symbol = image.faceSymbol ?? ""
        self.title = title
        label = tab.authoredLabel ?? spoken
        tint = image.ownColor("text_color") == nil ? nil : image.ownTintColor("text_color")
    }
}

final class SegmentHost: NSObject, UIGestureRecognizerDelegate, UITabBarDelegate, SegmentHosting {
    unowned let presenter: Presenter
    private var controls: [UInt32: ExactSegmentedControl] = [:]
    #if DEBUG
    package var syncCount = 0
    package var segmentSyncCount = 0
    package var barSyncCount = 0
    #endif
    private var adoptionDirty = true
    private var segmentsDirty = true
    private var barsDirty = true
    private var hadPendingTracking = false
    private var claimedIDs: Set<UInt32> = []
    /// The segmented control a tablist or radio group projects to, if any:
    /// a hatched node's platform object (LLP 1075.003.000 §3.2).
    func control(of id: UInt32) -> UISegmentedControl? { controls[id] }
    func bar(of id: UInt32) -> UITabBar? { bars[id] }
    /// Whether `id` is drawn as UIKit's segmented control or tab bar, its own tabs hidden behind it.
    func projects(_ id: UInt32) -> Bool { controls[id] != nil || bars[id] != nil }
    /// The image segment `index` of `id`'s control was drawn from.
    func drawn(of id: UInt32, segment index: Int) -> UIImage? { controls[id]?.icons[index]?.drawn }
    private var bars: [UInt32: ExactTabBar] = [:]
    private var sizes: [UInt32: CGSize] = [:]
    /// A segmented control's own size, with what it was measured from: its
    /// segments, their fonts and the text size. Measuring is UIKit laying out
    /// every segment, and a sync runs after every batch (a fling's fills).
    private var naturals: [UInt32: (source: String, size: CGSize)] = [:]
    private var hidden: [UInt32: Bool] = [:]
    private var members: [UInt32: [UInt32]] = [:]
    /// The tablist a tab container's bar has taken the place of, hidden here.
    private weak var adoptedList: NodeView?
    /// The last projection decision journaled per tablist, so each is said once.
    private var decisions: [UInt32: String] = [:]
    /// What the kernel decides UIKit draws for each group it draws a control for (`take`).
    private var groups: [UInt32: SegmentGroup] = [:]
    /// LLP 1080.001 D3: the bar or control standing in for a tablist, the
    /// tabs hidden for it, and the tablist hidden for a tab container's bar.
    func inspectionOwns(_ view: UIView) -> Bool { bars.values.contains { $0 === view } || controls.values.contains { $0 === view } }
    func hides(_ node: NodeView) -> Bool { members.values.contains { $0.contains(node.id) } || node === adoptedList }
    #if EXACT_INSPECT && os(iOS)
    /// The tab a point in `view` (a segmented control or tab bar standing in
    /// for a tablist) is over: inspect mode selects it (InspectIOS.swift).
    func tab(at point: CGPoint, in view: UIView) -> UInt32? {
        let owner: UInt32? = (view as? ExactSegmentedControl)?.ownerID ?? (view as? ExactTabBar)?.ownerID
        guard let owner, let ids = members[owner], !ids.isEmpty, view.bounds.width > 0, view.bounds.contains(point) else { return nil }
        // A tab bar: the item's button under the point, a gap nothing.
        if view is ExactTabBar {
            let boxes = InspectHost.buttonBoxes(in: view) // (in item order, right to left too)
            guard boxes.count == ids.count else { return nil }
            return boxes.firstIndex { $0.contains(point) }.map { ids[$0] }
        }
        return (view as? ExactSegmentedControl)?.segment(at: point).flatMap { ids.indices.contains($0) ? ids[$0] : nil }
    }
    #endif

    init(_ presenter: Presenter) { self.presenter = presenter; super.init() }

    private func contextTab(_ gesture: UIGestureRecognizer) -> NodeView? {
        guard let control = gesture.view as? UISegmentedControl else { return nil }
        return contextTab(at: gesture.location(in: control), in: control)
    }

    /// The tab whose `contextmenu` a long press at `point` in `control` runs.
    func contextTab(at point: CGPoint, in control: UISegmentedControl) -> NodeView? {
        guard let control = control as? ExactSegmentedControl,
              let ids = members[control.ownerID], control.bounds.width > 0,
              let owner = presenter.views[control.ownerID], available(owner) else { return nil }
        guard let index = control.segment(at: point), ids.indices.contains(index), let tab = presenter.views[ids[index]],
              !tab.disabled, tab.handlers.contains("contextmenu") else { return nil }
        return tab
    }

    func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        contextTab(gestureRecognizer) != nil
    }

    @objc private func longPressed(_ gesture: UILongPressGestureRecognizer) {
        guard gesture.state == .began, let control = gesture.view as? ExactSegmentedControl else { return }
        deliverLongPress(at: gesture.location(in: control), in: control)
    }

    func deliverLongPress(at point: CGPoint, in control: UISegmentedControl) {
        guard let control = control as? ExactSegmentedControl,
              let tab = contextTab(at: point, in: control) else { return }
        // UIKit cancels the pending segment tap. Opening a context action must
        // not first navigate to that tab, nor commit selection when lifted.
        control.cancelTracking(with: nil)
        #if !os(tvOS)
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        #endif
        tab.deliverContext(at: tab.convert(point, from: control))
    }

    /// The chosen member: a tab `aria-selected`, a radio `aria-checked`.
    static func chosen(_ tab: NodeView) -> Bool {
        tab.props[tab.props["accessibilityRole"] == "radio" ? "accessibilityChecked" : "accessibilitySelected"] == "true"
    }

    /// Keep enabled state independent of a route's temporary containment.
    /// Activation also requires a visible owner in a window. `visibility`
    /// is computed on the owner: a child may restore it to `visible`.
    private func available(_ owner: NodeView, forActivation: Bool = true) -> Bool {
        if owner.cssVisibilityHidden || owner.authoredInert { return false }
        for case let node as NodeView in presenter.logicalAncestry(of: owner) {
            if node.style["display"]?.string == "none" { return false }
        }
        guard forActivation else { return true }
        var ancestor: UIView? = owner
        while let view = ancestor {
            if view.isHidden { return false }
            ancestor = view.superview
        }
        return owner.window != nil
    }

    /// An image-only authored tab stays image-only in UIKit. Its accessible
    /// name belongs to the segment image; it is not a visible fallback title.
    /// A text-only tab's words are its title, and an `aria-label` that says
    /// otherwise its accessibility label (`SegmentFace`, LLP 1116 D6).
    private func content(_ tab: NodeView, at index: Int, in control: ExactSegmentedControl, traits: UITraitCollection) {
        let label = tab.segmentName
        if case .image(let icon)? = tab.segmentFace {
            let raster = icon.raster?.image.image
            // A transparent image carries the segment's accessible name when
            // the OS has no glyph; a nil image loses that native label.
            // A symbol in the control's tint, not the page's ink (`faceImage`).
            let source = raster.map({ UIImage(cgImage: $0) }) ?? icon.faceImage
            let identity: AnyObject = raster.map { $0 as AnyObject } ?? icon.image ?? icon
            let size = CGSize(width: max(1, icon.bounds.width), height: max(1, icon.bounds.height))
            if let old = control.icons[index], old.source === identity, old.size == size, old.label == label,
               old.configuration == source?.symbolConfiguration { return }
            // An image segment shows no title (a title-only face had set one).
            if control.titleForSegment(at: index)?.isEmpty == false { control.setTitle(nil, forSegmentAt: index) }
            let image = UIGraphicsImageRenderer(size: size).image { _ in
                guard let source else { return }
                let ratio = min(size.width / source.size.width, size.height / source.size.height)
                let fit = CGSize(width: source.size.width * ratio, height: source.size.height * ratio)
                source.draw(in: CGRect(x: (size.width - fit.width) / 2, y: (size.height - fit.height) / 2, width: fit.width, height: fit.height))
            }.withRenderingMode(.alwaysOriginal)
            image.accessibilityLabel = label
            control.setImage(image, forSegmentAt: index)
            control.icons[index] = (identity, size, label, source, source?.symbolConfiguration)
        } else if case .symbol(let name)? = tab.segmentFace {
            // A native tab's symbol, carrying its label (LLP 1069.011.000 D4).
            // A path is drawn at the control's body size, again as that changes (an SF Symbol follows it itself).
            let points = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traits).pointSize
            let size = FaceSymbol.isCustom(name) ? CGSize(width: points, height: points) : CGSize(width: -1, height: -1)
            if let old = control.icons[index], (old.source as? NSString) == name as NSString, old.size == size, old.label == label { return }
            let image = FaceSymbol.image(name, points: points) ?? UIGraphicsImageRenderer(size: CGSize(width: 1, height: 1)).image { _ in }
            if control.titleForSegment(at: index)?.isEmpty == false { control.setTitle(nil, forSegmentAt: index) }
            image.accessibilityLabel = label
            control.setImage(image, forSegmentAt: index)
            control.icons[index] = (name as NSString, size, label, image, image.symbolConfiguration)
        } else if case .title(let title)? = tab.segmentFace {
            control.icons.removeValue(forKey: index)
            if control.imageForSegment(at: index) != nil { control.setImage(nil, forSegmentAt: index) }
            if control.titleForSegment(at: index) != title { control.setTitle(title, forSegmentAt: index) }
        }
    }

    /// Journal why a tablist or radio group is or is not a segmented control, once per change.
    private func decide(_ owner: NodeView, _ decision: String) {
        guard decisions[owner.id] != decision else { return }
        decisions[owner.id] = decision
        presenter.session?.log("\(owner.props["accessibilityRole"] ?? "tablist") #\(owner.id): \(decision)")
    }

    private func restore(owner id: UInt32) {
        for childID in members.removeValue(forKey: id) ?? [] {
            if let child = presenter.views[childID] { child.isHidden = hidden.removeValue(forKey: childID) ?? false }
            else { hidden.removeValue(forKey: childID) }
        }
        if let control = controls.removeValue(forKey: id) {
            control.removeFromSuperview()
            presenter.views[id]?.applyBoxLayer()
            presenter.views[id]?.setNeedsDisplay()
        }
        removeBar(owner: id)
        clearSize(owner: id)
    }

    private func removeBar(owner id: UInt32) {
        guard let bar = bars.removeValue(forKey: id) else { return }
        bar.removeFromSuperview()
        clearSize(owner: id)
    }

    /// Forget `id`'s size without a report: the kernel forgets a group that left the role as the commit ends,
    /// `decline` reports a group that shows no control, and a new control reports its own size.
    private func clearSize(owner id: UInt32) {
        naturals.removeValue(forKey: id)
        sizes.removeValue(forKey: id)
    }

    /// The height `measure(_:_:)` reports for the control `sync` makes, at each `-exact-control-size`, for the
    /// session whose traits `container` carries (`ControlLink.segmentHeights`), which the kernel has before the
    /// layout that places a group. UIKit's control is one height whatever its segments: with titles, symbols, or
    /// pictures up to 100 points, 31 points on iOS 27.1 at text sizes L and AX5, with Bold Text and in the
    /// compact and regular size classes, and 83 on tvOS 27.0.
    static func heights(in container: UIView) -> [String: CGFloat] {
        let control = ExactSegmentedControl(ownerID: 0)
        control.insertSegment(withTitle: "", at: 0, animated: false)
        control.insertSegment(withTitle: "", at: 1, animated: false)
        container.addSubview(control)
        defer { control.removeFromSuperview() }
        // UIKit passes the container's traits on at the next trait update
        control.updateTraitsIfNeeded()
        let natural = control.intrinsicContentSize.height
        return Dictionary(uniqueKeysWithValues: SegmentSizesIOS.names.map { ($0, height(natural: natural, controlSize: $0)) })
    }

    /// A control's height: UIKit's own, and taller at a larger `-exact-control-size` (LLP 1069.011.001 D8).
    private static func height(natural: CGFloat, controlSize: String?) -> CGFloat {
        natural + SegmentSizesIOS.extra(controlSize)
    }

    /// `control`'s height in `owner` (`height(natural:controlSize:)`).
    private func height(_ owner: NodeView, _ control: UISegmentedControl) -> CGFloat {
        Self.height(natural: natural(owner.id, control).height, controlSize: owner.style["control_size"]?.string)
    }

    private func natural(_ id: UInt32, _ control: UISegmentedControl) -> CGSize {
        let fonts = [UIControl.State.normal, .selected].map { (control.titleTextAttributes(for: $0)?[.font] as? UIFont).map { "\($0.fontName) \($0.pointSize)" } ?? "" }
        let segments = (0..<control.numberOfSegments).map { "\(control.titleForSegment(at: $0) ?? "")|\(control.imageForSegment(at: $0)?.size ?? .zero)|\(control.widthForSegment(at: $0))" }
        let t = control.traitCollection
        let source = "\(segments)|\(fonts)|\(t.preferredContentSizeCategory.rawValue)|\(t.legibilityWeight.rawValue)"
        // A hatch's own look sizes it too: such a control is measured every time
        let customized = Self.customized(control)
        if !customized, let known = naturals[id], known.source == source { return known.size }
        // As equal segments: the width they fit in before the control
        // apportions a narrower box by their content (`sync`).
        let apportioned = control.apportionsSegmentWidthsByContent
        if apportioned { control.apportionsSegmentWidthsByContent = false }
        let size = control.intrinsicContentSize
        if apportioned { control.apportionsSegmentWidthsByContent = true }
        naturals[id] = customized ? nil : (source, size)
        return size
    }

    /// Report what layout cannot know of `owner`'s control: a tab bar's height, as it spans the box and takes the
    /// bottom safe area where it sits there, and a segmented control's that a hatch's look (a background image, a
    /// divider) sizes. UIKit's own segmented control is the height the kernel measured for its control size
    /// (`SegmentedMeasureCache`) and reports nothing; one a hatch's look no longer sizes withdraws its report.
    private func measure(_ owner: NodeView, _ control: UIView) {
        guard bars[owner.id] === control || controls[owner.id] === control, presenter.views[owner.id] === owner else { return }
        var size: CGSize?
        if let control = control as? UISegmentedControl {
            size = Self.customized(control) ? CGSize(width: 1, height: height(owner, control)) : nil
        } else {
            let box = owner.contentBox()
            guard box.width > 0 else { return }
            // A tab bar lays its items out in any width: none is its narrowest.
            // It spans the box's whole height (`placeBar`), so the content box
            // is at least its height less the padding and border above and
            // below, which may leave none.
            let bar = control.sizeThatFits(CGSize(width: box.width, height: 0)).height
            size = CGSize(width: 1, height: max(0, bar - (owner.layoutBounds.height - box.height)))
        }
        if let size, !(size.width.isFinite && size.height.isFinite && size.height >= 0) { return }
        guard sizes[owner.id] != size else { return }
        sizes[owner.id] = size
        presenter.queueIntrinsicSize(owner, generation: owner.loadGeneration, size)
    }

    /// Whether a hatch gave `control` a look of its own that sizes it: a background image or a divider.
    private static func customized(_ control: UISegmentedControl) -> Bool {
        control.backgroundImage(for: .normal, barMetrics: .default) != nil
            || control.dividerImage(forLeftSegmentState: .normal, rightSegmentState: .normal, barMetrics: .default) != nil
    }

    /// Hide the authored tabs the control stands in for, remembering how
    /// they were, once per membership.
    private func adopt(_ owner: NodeView, _ tabs: [NodeView]) {
        let ids = tabs.map(\.id)
        if members[owner.id] != ids {
            restore(owner: owner.id)
            members[owner.id] = ids
            for tab in tabs { hidden[tab.id] = tab.hiddenByHost; tab.isHidden = true }
        } else {
            for tab in tabs { tab.isHidden = true }
        }
    }

    /// Symbol-over-label tabs as a tab bar in the tablist's box. The tints
    /// are the authored ones — a selected symbol's and an unselected one's —
    /// so an app's accent is the tab bar's; unsaid, the platform's tint.
    private func project(_ owner: NodeView, _ tabs: [NodeView], _ faces: [TabBarFace]) {
        if let control = controls.removeValue(forKey: owner.id) {
            control.removeFromSuperview()
            owner.applyBoxLayer()
            owner.setNeedsDisplay()
        }
        adopt(owner, tabs)
        // A bar new under its owner is made and placed at once; one that showed moves with its owner in an animation
        // UIKit has open. A new selection on a bar that showed is UIKit's to animate, so it is set after the placement.
        let new = bars[owner.id]?.superview !== owner, shown = !new && presenter.showed(owner)
        owner.moveOrPlace(new: new) { placeBar(owner, tabs, faces, choosing: !shown) }
        if shown, let bar = bars[owner.id] { choose(bar, tabs, faces) }
    }

    /// `owner`'s tab bar, made if it has none, for `tabs` and their faces: its items and its place.
    private func placeBar(_ owner: NodeView, _ tabs: [NodeView], _ faces: [TabBarFace], choosing: Bool) {
        let bar = bars[owner.id] ?? {
            let value = ExactTabBar(ownerID: owner.id)
            value.delegate = self
            value.onMeasure = { [weak self, weak owner, weak value] in
                if let owner, let value { self?.measure(owner, value) }
            }
            value.onDirty = { [weak self] in self?.barsDirty = true }
            // A path's glyph is sized by the idiom and the size class (`FaceSymbol.tabBarPoints`): drawn again as either changes.
            value.registerForTraitChanges([
                UITraitUserInterfaceIdiom.self, UITraitHorizontalSizeClass.self,
                UITraitUserInterfaceStyle.self, UITraitPreferredContentSizeCategory.self,
                UITraitLegibilityWeight.self, UITraitAccessibilityContrast.self, UITraitLayoutDirection.self,
            ]) { [weak self] (bar: ExactTabBar, _: UITraitCollection) in
                bar.redrawPaths()
                self?.barsDirty = true
            }
            bars[owner.id] = value
            return value
        }()
        // Across the content box, its edges on the pixel grid, the box's whole
        // height: a tablist padded at a side keeps its tabs inside the padding,
        // as the web lays them out.
        let box = owner.contentBox(), origin = owner.grid?.origin ?? .zero, scale = presenter.gridScale(under: origin)
        let left = PixelGrid.length(box.minX, from: origin, vertical: false, scale: scale), right = PixelGrid.length(box.maxX, from: origin, vertical: false, scale: scale)
        let frame = CGRect(x: left, y: owner.bounds.minY, width: right - left, height: owner.bounds.height)
        assign(bar, \.isUserInteractionEnabled, available(owner, forActivation: false))
        assign(bar, \.accessibilityLabel, owner.props["accessibilityLabel"])
        let current = bar.items ?? []
        // Made with the symbol and, for a path, the size its glyph was drawn at.
        let points = FaceSymbol.tabBarPoints(bar.window != nil ? bar.traitCollection : owner.traitCollection)
        let made = { (symbol: String) in FaceSymbol.isCustom(symbol) ? "\(points)|\(symbol)" : symbol }
        if current.count != faces.count || zip(current, faces).contains(where: { $0.title != $1.title || $0.madeWith != made($1.symbol) }) {
            bar.setItems(faces.enumerated().map { index, face in
                let item = TabBarItem(title: face.title, image: FaceSymbol.image(face.symbol, points: points), tag: index)
                item.selectedImage = TabFace.filled(TabFace.base(face.symbol))
                item.made = made(face.symbol)
                return item
            }, animated: false)
        }
        for ((item, tab), face) in zip(zip(bar.items ?? [], tabs), faces) {
            assign(item, \.isEnabled, !tab.disabled)
            #if os(iOS)
            let spring = tab.props["springload"] == "true" && !tab.disabled && !tab.formDisabled && !tab.inert
            if item.isSpringLoaded != spring { item.isSpringLoaded = spring }
            #endif
            if tab.disabled || tab.ariaUnavailable { item.accessibilityTraits.insert(.notEnabled) }
            else { item.accessibilityTraits.remove(.notEnabled) }
            // Its test id is the tab's (LLP 1116 D2).
            if item.accessibilityIdentifier != tab.props["testId"] { item.accessibilityIdentifier = tab.props["testId"] }
            // Its name is the tab's, as the hidden tab's was (astra's code review).
            if item.accessibilityLabel != face.label { item.accessibilityLabel = face.label }
        }
        if choosing { choose(bar, tabs, faces) }
        if bar.superview !== owner { owner.addSubview(bar) }
        // Set frame after joining `owner`: UIKit resets a newly added `UITabBar`'s height to its intrinsic bar height.
        if bar.frame != frame { bar.frame = frame }
        owner.bringSubviewToFront(bar)
        measure(owner, bar)
    }

    /// `bar`'s selected item, the selected tab's. It takes the authored accent, else UIKit's tint; the rest keep the
    /// bar's own face. (Title attributes through a UITabBarAppearance replace the bar's own rendering of every title;
    /// not used.)
    private func choose(_ bar: UITabBar, _ tabs: [NodeView], _ faces: [TabBarFace]) {
        let selected = tabs.firstIndex { $0.props["accessibilitySelected"] == "true" }
        let item = selected.flatMap { bar.items?[$0] }
        if bar.selectedItem !== item { bar.selectedItem = item }
        if let selected, bar.tintColor != faces[selected].tint { bar.tintColor = faces[selected].tint }
    }

    func tabBar(_ tabBar: UITabBar, didSelect item: UITabBarItem) {
        guard let bar = tabBar as? ExactTabBar, let ids = members[bar.ownerID], ids.indices.contains(item.tag),
              let tab = presenter.views[ids[item.tag]], !tab.disabled,
              let owner = presenter.views[bar.ownerID], available(owner) else { sync(); return }
        presenter.press(tab.id)
    }

    /// What the kernel decides UIKit draws for each tablist and radio group a batch says changed (`Batch.segmentGroups`),
    /// taken before the batch's ops apply: `sync` draws exactly that, and the kernel has laid each group out for it.
    func take(_ said: [SegmentGroup]) {
        guard !said.isEmpty else { return }
        adoptionDirty = true
        for group in said {
            let oldKind = groups[group.id]?.kind
            let touchesBar = group.kind == .tabBar || oldKind == .tabBar || bars[group.id] != nil
            let touchesSegment = (group.kind != nil && group.kind != .tabBar)
                || (oldKind != nil && oldKind != .tabBar) || controls[group.id] != nil
            if touchesBar { barsDirty = true }
            if touchesSegment || !touchesBar { segmentsDirty = true }
            groups[group.id] = group.kind == nil ? nil : group
        }
    }

    func markDirty() {
        adoptionDirty = true
        segmentsDirty = true
        barsDirty = true
    }

    private func isClaimed(_ owner: NodeView) -> Bool {
        owner.props["accessibilityRole"] == "tablist" && (presenter.navigationAdopts(tablist: owner) || presenter.navigationScopes(tablist: owner))
    }

    private func groupAffected(_ group: SegmentGroup, changed: Set<UInt32>, touched: Set<UInt32>) -> Bool {
        if changed.contains(group.id) || touched.contains(group.id) { return true }
        if group.members.contains(where: { changed.contains($0) || touched.contains($0) }) { return true }
        guard let owner = presenter.views[group.id] else { return true }
        if touched.count > 16 { return true }
        return touched.contains { id in
            guard let ancestor = presenter.views[id] else { return false }
            return presenter.logicalAncestry(of: owner).contains { $0 === ancestor }
        }
    }

    func syncBatch(empty: Bool, changed: Set<UInt32>, touched: Set<UInt32>, controlReads: Set<UInt32>?, controls controlsFlag: Bool, rootTabs: Bool, splitChanged: Bool) {
        if !empty {
            let hasBars = !bars.isEmpty || groups.values.contains { $0.kind == .tabBar }
            let hasSegments = !controls.isEmpty || groups.values.contains { $0.kind != .tabBar }
            if rootTabs || splitChanged {
                adoptionDirty = true
                if hasBars { barsDirty = true }
                if hasSegments || !presenter.carrying("role:tablist").isEmpty { segmentsDirty = true }
            }
            if controlsFlag && controlReads == nil {
                if hasBars { barsDirty = true }
                if hasSegments { segmentsDirty = true }
            } else if let reads = controlReads, !reads.isEmpty {
                for group in groups.values {
                    if reads.contains(group.id) || group.members.contains(where: reads.contains) {
                        if group.kind == .tabBar { barsDirty = true } else { segmentsDirty = true }
                    }
                }
            }
            if !changed.isEmpty || !touched.isEmpty {
                for group in groups.values {
                    if group.kind == .tabBar {
                        if !barsDirty, groupAffected(group, changed: changed, touched: touched) { barsDirty = true }
                    } else if !segmentsDirty, groupAffected(group, changed: changed, touched: touched) {
                        segmentsDirty = true
                    }
                }
                for id in controls.keys where !segmentsDirty && (changed.contains(id) || touched.contains(id) || presenter.views[id] == nil) {
                    segmentsDirty = true
                }
                for id in bars.keys where !barsDirty && (changed.contains(id) || touched.contains(id) || presenter.views[id] == nil) {
                    barsDirty = true
                }
                if !adoptionDirty {
                    for tablist in presenter.carrying("role:tablist") where changed.contains(tablist.id) || touched.contains(tablist.id) {
                        adoptionDirty = true
                        break
                    }
                }
            }
        }
        let currentAdopted = presenter.carrying("role:tablist").first { presenter.navigationAdopts(tablist: $0) }
        var adoptionChanged = currentAdopted !== adoptedList
        for group in groups.values {
            let owner = presenter.views[group.id]
            let claimed = owner.map(isClaimed) ?? false
            if owner == nil || claimed != claimedIDs.contains(group.id) {
                adoptionChanged = true
                if group.kind == .tabBar { barsDirty = true } else { segmentsDirty = true }
            }
        }
        let hasPending = controls.values.contains(where: \.pending)
        let runSegments = segmentsDirty || hasPending || hadPendingTracking
        let runBars = barsDirty
        let runAdoption = adoptionDirty || adoptionChanged
        guard runAdoption || runSegments || runBars else { return }
        sync(segments: runSegments, bars: runBars, adoption: runAdoption)
    }

    func sync() { sync(segments: true, bars: true, adoption: true) }

    private func sync(segments runSegments: Bool, bars runBars: Bool, adoption runAdoption: Bool) {
        #if DEBUG
        syncCount += 1
        #endif
        if runAdoption {
            // A tablist whose place a tab container's bar takes is the container's (LLP 1075.003 §3.7), and a search
            // bar's scope bar takes a filter: either is hidden, and draws nothing of its own. One tablist at most is
            // adopted (`NavigationHost.adoptedTablist`), known by its view: after a restart the new tablist has the old
            // one's id. The old one is shown again only while the presenter holds it: a leaving view keeps its look until
            // its exit ends.
            let adopted = presenter.carrying("role:tablist").first { presenter.navigationAdopts(tablist: $0) }
            if adopted !== adoptedList {
                if let old = adoptedList, presenter.views[old.id] === old { old.hiddenByHost = false }
                adopted?.hiddenByHost = true
                adoptedList = adopted
            }
        }
        let dragEvents: Set<String> = ["drop", "dragenter", "dragover", "dragleave"]
        if runBars {
            #if DEBUG
            barSyncCount += 1
            #endif
            var drawnBars = Set<UInt32>()
            for group in Array(groups.values) where group.kind == .tabBar {
                guard let owner = presenter.views[group.id] else { groups[group.id] = nil; claimedIDs.remove(group.id); continue }
                let claimed = isClaimed(owner)
                if claimed { claimedIDs.insert(group.id) } else { claimedIDs.remove(group.id) }
                // Its members by their ids, wherever their views are
                let tabs = group.members.compactMap { presenter.views[$0] }
                guard !claimed, tabs.count == group.members.count else { continue }
                let hearsDrags = !owner.handlers.isDisjoint(with: dragEvents) || tabs.contains { !$0.handlers.isDisjoint(with: dragEvents) }
                // Keep the group authored when it or a tab hears a drag, as a drop over `UITabBar` reaches no tab
                // (LLP 1094.002 D5); a tab that only springs keeps its item
                guard !hearsDrags else { continue }
                drawnBars.insert(owner.id)
                owner.accessibilityTraits.remove(.tabBar)
                decide(owner, "projected to UITabBar (\(tabs.count) items)")
                for tab in tabs { tab.rejectNativeActiveProperties(on: "UITabBarItem") }
                project(owner, tabs, tabs.map(TabBarFace.of))
            }
            for id in Array(bars.keys) where !drawnBars.contains(id) {
                if controls[id] == nil { restore(owner: id) } else { removeBar(owner: id) }
            }
            for id in Array(decisions.keys) where !drawnBars.contains(id) && controls[id] == nil && (groups[id] == nil || groups[id]?.kind == .tabBar) {
                decisions.removeValue(forKey: id)
            }
            barsDirty = false
        }
        if runSegments {
            #if DEBUG
            segmentSyncCount += 1
            #endif
            var drawnSegments = Set<UInt32>()
            for group in Array(groups.values) where group.kind != .tabBar {
                guard let owner = presenter.views[group.id] else { groups[group.id] = nil; claimedIDs.remove(group.id); continue }
                let claimed = isClaimed(owner)
                if claimed { claimedIDs.insert(group.id) } else { claimedIDs.remove(group.id) }
                // Its members by their ids, wherever their views are
                let tabs = group.members.compactMap { presenter.views[$0] }
                guard !claimed, tabs.count == group.members.count else { continue }
                let hearsDrags = !owner.handlers.isDisjoint(with: dragEvents) || tabs.contains { !$0.handlers.isDisjoint(with: dragEvents) }
                // Keep the group authored when it or a tab declares `springload` or a drag event handler,
                // so that `UISegmentedControl` does not hide the nodes that declare them (LLP 1094.002 D5)
                if hearsDrags || owner.props["springload"] != nil || tabs.contains(where: { $0.props["springload"] != nil }) {
                    continue
                }
                drawnSegments.insert(owner.id)
                owner.accessibilityTraits.remove(.tabBar)
                removeBar(owner: owner.id)
                decide(owner, "projected to UISegmentedControl (\(tabs.count) segments)")
                for tab in tabs { tab.rejectNativeActiveProperties(on: "UISegmentedControl") }
                adopt(owner, tabs)
                // The control's content, box and segments' layout follow the tablist's (`moveOrPlace`): a control new
                // under it takes its place at once, one that showed moves and lays its segments out in an animation UIKit
                // has open, as UIKit's own control resized in one does, and with none open it is laid out at once, as
                // its parts would otherwise slide from where an earlier layout put them. A new choice on a control that
                // showed is UIKit's to animate, at its next layout, so it is set after the control is laid out; any
                // other choice is set with its content.
                let new = controls[owner.id]?.superview !== owner, shown = !new && presenter.showed(owner)
                UIView.performWithoutAnimation { segment(owner, tabs, choosing: !shown) }
                owner.moveOrPlace(new: new) { place(owner) }
                if shown, let control = controls[owner.id] { choose(control, tabs) }
            }
            for id in Array(controls.keys) where !drawnSegments.contains(id) {
                if bars[id] == nil { restore(owner: id) } else if let control = controls.removeValue(forKey: id) {
                    control.removeFromSuperview()
                    presenter.views[id]?.applyBoxLayer()
                    presenter.views[id]?.setNeedsDisplay()
                }
            }
            for id in Array(decisions.keys) where !drawnSegments.contains(id) && bars[id] == nil {
                decisions.removeValue(forKey: id)
            }
            hadPendingTracking = controls.values.contains(where: \.pending)
            segmentsDirty = hadPendingTracking
        }
        adoptionDirty = false
        // A tablist UIKit draws no control for keeps its authored tabs and tells VoiceOver it is a tab bar
        // (LLP 1035.001 D10)
        let drawn = Set(controls.keys).union(bars.keys)
        for tablist in presenter.carrying("role:tablist") where !drawn.contains(tablist.id) && Self.kept(tablist) && tablist !== adoptedList {
            tablist.accessibilityTraits.insert(.tabBar)
        }
    }

    /// Whether `tablist` is one the kernel can draw as a control and kept its tabs as authored: not vertical, and
    /// with no written `appearance: none` (LLP 1039 D6).
    private static func kept(_ tablist: NodeView) -> Bool {
        tablist.props["accessibilityRole"] == "tablist" && SegmentGroups.owns(tablist) && tablist.props["accessibilityOrientation"] != "vertical"
            && !(tablist.wrote("appearance") && tablist.style["appearance"]?.string == "none")
    }

    /// `owner`'s segmented control, made if it has none, for `tabs`: its segments and its state, its choice too where
    /// `choosing` (`place` puts it in its box).
    private func segment(_ owner: NodeView, _ tabs: [NodeView], choosing: Bool) {
        let control = controls[owner.id] ?? {
            let value = ExactSegmentedControl(ownerID: owner.id)
            value.addTarget(self, action: #selector(changed(_:)), for: .valueChanged)
            let context = UILongPressGestureRecognizer(target: self, action: #selector(longPressed(_:)))
            context.delegate = self
            value.addGestureRecognizer(context)
            value.onDirty = { [weak self] in self?.segmentsDirty = true }
            // A path segment is drawn at the body size: again as the text size changes.
            value.registerForTraitChanges([
                UITraitPreferredContentSizeCategory.self, UITraitUserInterfaceStyle.self,
                UITraitLegibilityWeight.self, UITraitAccessibilityContrast.self, UITraitLayoutDirection.self,
            ]) { [weak self] (control: ExactSegmentedControl, _: UITraitCollection) in
                control.redrawPaths()
                self?.segmentsDirty = true
            }
            controls[owner.id] = value
            return value
        }()
        assign(control, \.isEnabled, available(owner, forActivation: false))
        // The authored colour belongs to UIKit's control, within its native height and corners.
        assign(control, \.backgroundColor, owner.uiColor("background_color"))
        owner.applyBoxLayer()
        owner.setNeedsDisplay()
        control.accessibilityLabel = owner.props["accessibilityLabel"]
        if control.numberOfSegments != tabs.count {
            control.removeAllSegments()
            control.icons.removeAll()
            for index in tabs.indices { control.insertSegment(withTitle: "", at: index, animated: false) }
        }
        let traits = control.window != nil ? control.traitCollection : owner.traitCollection
        for (index, tab) in tabs.enumerated() {
            content(tab, at: index, in: control, traits: traits)
            if control.isEnabledForSegment(at: index) == tab.disabled {
                control.setEnabled(!tab.disabled, forSegmentAt: index)
            }
        }
        control.accessibilityIdentifier = owner.props["testId"]
        control.segmentLabels = tabs.map { LabelledSegmentedControl.segmentLabel($0) }
        control.segmentIDs = tabs.map { $0.props["testId"] }
        control.segmentOwners = tabs.map(\.id)
        control.segmentUnavailable = tabs.map { $0.disabled || $0.ariaUnavailable }
        if choosing { choose(control, tabs) }
        // Joins its owner holding its segments, choice, and initial frame: UIKit animates a choice or initial
        // layout made in a window, so a control given its first choice there would slide to it as it first shows
        if control.superview !== owner {
            let box = owner.contentBox()
            let h = height(owner, control)
            control.frame = CGRect(x: box.minX, y: box.midY - h / 2, width: box.width, height: h)
            assign(control, \.apportionsSegmentWidthsByContent, control.frame.width + 0.5 < natural(owner.id, control).width)
            control.layoutIfNeeded()
            owner.addSubview(control)
            control.updateTraitsIfNeeded()
        }
    }

    /// `control`'s choice, the chosen tab's.
    private func choose(_ control: ExactSegmentedControl, _ tabs: [NodeView]) {
        let selected = tabs.firstIndex(where: Self.chosen) ?? UISegmentedControl.noSegment
        // A choice the finger made and the control has not reported yet
        // stays; resetting it would make the report name the old segment.
        if control.selectedSegmentIndex != selected, !control.pending {
            control.selectedSegmentIndex = selected
        }
        if control.selectedSegmentIndex == selected { control.settled = selected }
    }

    /// `owner`'s control in its box, and its segments laid out there.
    private func place(_ owner: NodeView) {
        guard let control = controls[owner.id] else { return }
        // As wide as the content box and its own height, centred in it
        // (LLP 1116.019 D1): a taller box (an authored height, a stretch)
        // does not stretch UIKit's control, as a hand-built screen's
        // never is. A shorter box does not shrink it either: until the
        // runtime answers `measure`, the box is the hidden tabs' height, and
        // UIKit leaves the selected segment's thumb where a shorter layout
        // put it until a push into the screen ends (iOS 27.1).
        let box = owner.contentBox()
        let height = height(owner, control)
        let frame = CGRect(x: box.minX, y: box.midY - height / 2, width: box.width, height: height)
        if control.frame != frame { control.frame = frame }
        owner.bringSubviewToFront(control)
        measure(owner, control)
        // Equal segments where they fit; in a narrower box UIKit gives
        // each segment its content's share, so "Temperature" keeps its
        // letters beside "Length" (LLP 1116.004 D2).
        assign(control, \.apportionsSegmentWidthsByContent, frame.width + 0.5 < natural(owner.id, control).width)
        if !control.pending { control.layoutIfNeeded() }
    }

    @objc private func changed(_ sender: ExactSegmentedControl) {
        sender.settled = sender.selectedSegmentIndex
        guard let ids = members[sender.ownerID], ids.indices.contains(sender.selectedSegmentIndex),
              let tab = presenter.views[ids[sender.selectedSegmentIndex]], !tab.disabled,
              let owner = presenter.views[sender.ownerID], available(owner) else { sync(); return }
        #if os(iOS)
        if presenter.textSelection.hasActiveSelection { presenter.textSelection.clear() }
        guard presenter.views[tab.id] === tab, !tab.disabled else { sync(); return }
        #endif
        presenter.press(tab.id)
    }

    #if EXACT_INSPECT
    /// Agent activation names the authored tab even though UIKit owns its pixels.
    func activate(_ node: NodeView, before: (CGPoint?) -> Bool = { _ in true }) -> Bool? {
        // A segment in the route's bar takes precedence over its hidden content control.
        if let shown = presenter.navigationBarSegment(node) {
            guard !node.disabled, !node.ariaUnavailable else { return false }
            let point = shown.control.convert(CGPoint(x: shown.segment.midX, y: shown.segment.midY), to: nil)
            guard before(point), !node.disabled, !node.inert, !node.ariaUnavailable, presenter.views[node.id] === node else { return false }
            presenter.press(node.id)
            return true
        }
        guard let entry = members.first(where: { $0.value.contains(node.id) }) else { return nil }
        guard let owner = presenter.views[entry.key], available(owner), !node.disabled else { return false }
        let drawn = drawn(node)
        let point = drawn.map { $0.control.convert(CGPoint(x: $0.segment.midX, y: $0.segment.midY), to: nil) }
        guard before(point), available(owner), !node.disabled, !node.inert, presenter.views[node.id] === node else { return false }
        presenter.press(node.id)
        return true
    }

    /// Where a finger aimed at tab `node` lands, for a segment a control
    /// draws (LLP 1080.000 D4; r5 weather): the control, and the segment's
    /// box in it — its segment view's, else an equal share. Nil for a node no
    /// segmented control draws (a tab bar's items are UIKit's private views).
    func drawn(_ node: NodeView) -> (control: UIControl, segment: CGRect)? {
        if let scope = presenter.navigationBarSegment(node) { return scope }
        guard let entry = members.first(where: { $0.value.contains(node.id) }), let control = controls[entry.key],
              let index = entry.value.firstIndex(of: node.id), control.numberOfSegments == entry.value.count else { return nil }
        let views = control.segmentViews
        if views.count == control.numberOfSegments { return (control, views[index].convert(views[index].bounds, to: control)) }
        let share = control.bounds.width / CGFloat(entry.value.count)
        let slot = control.effectiveUserInterfaceLayoutDirection == .rightToLeft ? entry.value.count - 1 - index : index
        return (control, CGRect(x: share * CGFloat(slot), y: 0, width: share, height: control.bounds.height))
    }
    #endif

    /// The tab bar a tablist is drawn as (`project`) and the item standing
    /// for the tab `node` is (or is in), or nil.
    func barItem(of node: NodeView) -> (bar: UITabBar, item: UITabBarItem)? {
        for (owner, ids) in members {
            guard let bar = bars[owner], let items = bar.items, items.count == ids.count,
                  let index = ids.firstIndex(where: { id in id == node.id || presenter.views[id].map { node.isDescendant(of: $0) } == true })
            else { continue }
            return (bar, items[index])
        }
        return nil
    }

    func observation(_ node: NodeView) -> [String: Any]? {
        if let entry = members.first(where: { $0.value.contains(node.id) }), let bar = bars[entry.key],
           let index = entry.value.firstIndex(of: node.id) {
            return ["view": "UITabBar", "item": index, "items": bar.items?.count ?? 0,
                    "selected": bar.selectedItem.map(\.tag) ?? -1]
        }
        guard let entry = members.first(where: { $0.value.contains(node.id) }),
              let control = controls[entry.key], let segment = entry.value.firstIndex(of: node.id) else { return nil }
        return ["view": "UISegmentedControl", "segment": segment,
                "selected": control.selectedSegmentIndex, "segments": control.numberOfSegments]
    }

    func forgetReports() {
        sizes.removeAll()
        groups.removeAll()
        claimedIDs.removeAll()
        markDirty()
        presenter.intrinsicSizes.removeAll { $0.view.map(SegmentGroups.owns) ?? true }
    }

    func reset() {
        if let adopted = adoptedList, presenter.views[adopted.id] === adopted { adopted.hiddenByHost = false }
        adoptedList = nil
        for (childID, wasHidden) in hidden {
            presenter.views[childID]?.isHidden = wasHidden
        }
        for control in controls.values { control.removeFromSuperview() }
        for bar in bars.values { bar.removeFromSuperview() }
        controls.removeAll()
        bars.removeAll()
        members.removeAll()
        hidden.removeAll()
        sizes.removeAll()
        naturals.removeAll()
        decisions.removeAll()
        groups.removeAll()
        claimedIDs.removeAll()
        hadPendingTracking = false
        markDirty()
    }
}
#endif
