// @ref LLP 1141.004 D3 — a hosted item: a header's readout (`role="status"`),
// the one element the bar has no object of its own for, shown in
// `UIBarButtonItem(customView:)` by its own views, lifted out of the header
// while the bar shows it.
//
// The element is given a block that fits its content inside the room the bar
// gives an item (`barItemBlocks`, told with the other blocks by `OwnersIOS`),
// and its laid-out size is the custom view's. The header is covered by a bar
// (`HostCover.bar`), which takes it out of the page and lays out only the
// blocks inside it.
//
// The element keeps its place in the authored tree: its parent, for the walks
// that follow that tree (`LiftedNodes.parent(of:)`: events, `aria-hidden`,
// focus), and its place among that parent's children, which the header rule
// reads (`recordedIDs(of:)`) so the next projection finds it where it was.
#if os(iOS)
import UIKit
import ExactKit

/// What holds a hosted element's view, at the kernel's frames: the block's
/// own space.
final class HostedStand: UIView, HoldsBarReadout {
    /// The element's parent in the authored tree.
    weak var parent: NodeView?
    var barTint: UIColor { (superview as? HostedItemView)?.barTint ?? tintColor }

    /// Whatever takes the element out, its item first keeps a picture of it.
    override func willRemoveSubview(_ subview: UIView) {
        (superview as? HostedItemView)?.keepPicture()
        super.willRemoveSubview(subview)
    }
}

/// Reads the tint a readout's item has in its bar. Hidden, and never dimmed (`.normal`), so its
/// `tintColor` is the one the item inherits as it was before UIKit greyed the bar behind an alert.
private final class BarTintView: UIView {
    /// In a window, its tint changed or it entered the window.
    var changed: (() -> Void)?

    init() {
        super.init(frame: .zero)
        isHidden = true
        tintAdjustmentMode = .normal
    }
    required init?(coder: NSCoder) { nil }

    override func tintColorDidChange() {
        super.tintColorDidChange()
        if window != nil { changed?() }
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { changed?() }
    }
}

/// A readout's custom view: the element at its laid-out size.
final class HostedItemView: UIView {
    let stand = HostedStand()
    let node: NodeView
    private let tint = BarTintView()
    /// The tint the item has in its bar, undimmed.
    var barTint: UIColor { tint.tintColor }
    /// The element's laid-out size as last shown: its frame's far edges in
    /// the block. The bridge sends no margins, so a trailing or bottom
    /// margin is not kept (LLP 1141.004 D3).
    private(set) var size = CGSize.zero
    /// What the element showed as it left or lost its size (`keepPicture`).
    private(set) var picture: UIView?
    enum Edge { case leading, trailing }
    /// Where the element is drawn in an item UIKit makes wider than it (a
    /// spinner alone, in an item of UIKit's minimum width): at the bar's edge
    /// for the item nearest it (`NavigationHost.project`), on the bar's layout
    /// margin where a wider item's edge falls; otherwise centred, as UIKit's own
    /// spinner draws in a custom view's frame.
    var edge: Edge? { didSet { if edge != oldValue { setNeedsLayout() } } }
    var reconcileEdge: (() -> Void)?
    weak var reconcileEdgeOwner: AnyObject?
    private var relay: MountRelay?
    private var readout: UIAccessibilityElement?
    private lazy var width = widthAnchor.constraint(equalToConstant: 0)
    private lazy var height = heightAnchor.constraint(equalToConstant: 0)

    init(node: NodeView, parent: NodeView) {
        self.node = node
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([width, height])
        stand.parent = parent
        addSubview(stand)
        addSubview(tint)
        tint.changed = { [weak node] in node?.presenter?.controls.barReadoutChanged() }
        if let presenter = node.presenter { relay = MountRelay(presenter, mount: self) }
        // A bar item stays bar-sized at the accessibility text sizes, where a long press shows it
        // larger (LLP 1141.004 D3); UIKit shows the viewer only at those sizes.
        addInteraction(UILargeContentViewerInteraction())
        registerForTraitChanges([UITraitLayoutDirection.self]) { (view: HostedItemView, _) in view.setNeedsLayout() }
    }
    required init?(coder: NSCoder) { nil }

    /// Follow `inert` and `aria-hidden` on the element's logical ancestors,
    /// which UIKit does not see past the lift. Returns whether it changed.
    @discardableResult
    func syncHidden() -> Bool {
        let hidden = node.inert || node.authoredAriaHidden
        guard accessibilityElementsHidden != hidden else { return false }
        accessibilityElementsHidden = hidden
        return true
    }

    /// Follow the element's laid-out size, and `aria-hidden` and `inert` on
    /// its logical ancestors, which UIKit does not see past the lift.
    /// Returns whether the size and hidden state changed.
    func refit() -> (sized: Bool, hiddenChanged: Bool) {
        let hiddenChanged = syncHidden()
        let laid = CGSize(width: max(0, node.placedFrame.maxX), height: max(0, node.placedFrame.maxY))
        guard laid != size else { return (false, hiddenChanged) }
        size = laid
        // An element that loses its size leaves the bar at the size it had.
        if laid != .zero { resize() }
        return (true, hiddenChanged)
    }

    /// Whether the element has a size: its item is in the bar only then. A new
    /// element is laid out a batch after its item is made, in the block the
    /// item gives it, and UIKit brings an item in at the size its view has.
    /// One that already had a frame (laid out in the page) comes in at it, and
    /// one emptied in place leaves only if its box collapses (no padding or
    /// authored size).
    var shows: Bool { size != .zero }
    static func shows(_ item: UIBarButtonItem) -> Bool { (item.customView as? HostedItemView)?.shows ?? true }

    /// The element leaves the item or loses its size, and the item keeps a
    /// picture of it: UIKit takes an item out of the bar with an animation that
    /// shows its view, which would otherwise show nothing.
    fileprivate func keepPicture() {
        guard picture == nil, window != nil, !stand.bounds.isEmpty, let still = stand.snapshotView(afterScreenUpdates: false) else { return }
        still.frame = stand.frame
        addSubview(still)
        picture = still
        readout = nil
        largeContent(nil)
    }

    /// The element has a size again: the item shows it.
    fileprivate func dropPicture() {
        picture?.removeFromSuperview()
        picture = nil
    }

    /// What VoiceOver says of the readout: its name, its `aria-label` or the words it shows, and under an
    /// `aria-label` those words as its value where they differ. A control in it keeps a stop of its own
    /// (`readoutControls`), so its words are in neither. Nil where VoiceOver finds no readout: `aria-hidden`
    /// or `inert` takes it out, `visibility` hides all of it, it is itself a control, or it names nothing.
    private var spoken: (label: String, value: String?)? {
        guard !node.inert, !node.authoredAriaHidden, !node.hiddenWhole, node.props["accessibilityRole"] == "status" else { return nil }
        let controls = controlIDs
        guard !controls.contains(node.id) else { return nil }
        func words(naming: Bool) -> String {
            node.exposedContent(naming: naming, excluding: controls).trimmingCharacters(in: .whitespacesAndNewlines)
        }
        let label = node.authoredLabel ?? words(naming: true)
        let said = label.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !said.isEmpty else { return nil }
        let text = node.authoredLabel == nil ? "" : words(naming: false)
        return (label, text.isEmpty || text == said ? nil : text)
    }

    /// The readout's stop and its Large Content Viewer title, from what it holds now; none while a
    /// picture stands for it (`keepPicture`). A native control in it is made after the batch's ops, or
    /// once the bar has taken the readout (`ControlHost.sync`, `syncShown`), so this follows those
    /// (`BarHosted.name`). Returns the readout's name, which is also its overflow entry's title.
    fileprivate func updateReadout() -> String? {
        let spoken = spoken
        guard picture == nil, let (label, value) = spoken else {
            readout = nil
            largeContent(nil)
            return spoken?.label
        }
        let element = readout ?? UIAccessibilityElement(accessibilityContainer: self)
        if element.accessibilityLabel != label { element.accessibilityLabel = label }
        if element.accessibilityValue != value { element.accessibilityValue = value }
        // The viewer shows what VoiceOver says: the name, then the words where they differ.
        largeContent(value.map { "\(label), \($0)" } ?? label)
        if readout == nil {
            element.accessibilityTraits = .staticText
            element.accessibilityFrameInContainerSpace = bounds
            readout = element
        }
        return label
    }

    /// The Large Content Viewer's title, or nil for none.
    private func largeContent(_ title: String?) {
        if showsLargeContentViewer != (title != nil) { showsLargeContentViewer = title != nil }
        if largeContentTitle != title { largeContentTitle = title }
    }

    override var accessibilityElements: [Any]? {
        get {
            guard node.props["accessibilityRole"] == "status" else { return super.accessibilityElements }
            let stops: [NSObject] = readout.map { [$0] } ?? []
            return stops + Self.readoutControls(in: stand)
        }
        set { super.accessibilityElements = newValue }
    }

    /// Whether a view this faint holds no stop of its own: its controls' words are the readout's (`readoutControls`).
    static func hidesStops(alpha: CGFloat) -> Bool { alpha <= 0.01 }

    /// What keeps a stop of its own (`readoutControls`), by id: an inline link's run, a button's node,
    /// or the node a native control is in. A Markdown atom's element answers its paragraph's id, which
    /// is not taken: the words around the atom are the readout's. Nor is the readout's own id for a
    /// UIKit control put straight into its plain box (a native hatch's), which is none of its words.
    private var controlIDs: Set<UInt32> {
        Set(Self.readoutControls(in: stand).compactMap { control in
            guard let view = control as? UIView else {
                return (control as? InspectionOwned)?.inspectionViewId.flatMap { node.presenter?.views[$0] == nil ? $0 : nil }
            }
            guard view.isDescendant(of: stand) else { return nil }
            for case let owner as NodeView in sequence(first: view, next: \.superview).prefix(while: { $0 !== stand }) {
                return owner === node && owner !== view && node.kind == "view" ? nil : owner.id
            }
            return nil
        })
    }

    /// The readout speaks for its passive content. Its controls keep their
    /// own stops, in the order their UIKit containers expose them.
    private static func readoutControls(in object: NSObject) -> [NSObject] {
        let view = object as? UIView
        if let view, view.isHidden || hidesStops(alpha: view.alpha) || view.accessibilityElementsHidden { return [] }
        // UIKit's own control or text view is an element only once its accessibility code has loaded, and
        // one made of parts (a segmented control) holds its elements: it is kept whole, so a readout is
        // named the same before VoiceOver is on.
        if object is UIControl || object is UITextView { return [object] }
        if object.isAccessibilityElement {
            let traits: UIAccessibilityTraits = [.button, .link, .adjustable, .toggleButton, .searchField]
            let control = object.accessibilityRespondsToUserInteraction || !object.accessibilityTraits.intersection(traits).isEmpty
            return control ? [object] : []
        }
        let children: [Any]
        if let declared = object.accessibilityElements {
            children = declared
        } else {
            let count = object.accessibilityElementCount()
            if count > 0, count != NSNotFound {
                children = (0..<count).compactMap { object.accessibilityElement(at: $0) }
            } else {
                children = NodeView.accessibilityOrder(view?.subviews ?? [])
            }
        }
        return children.compactMap { $0 as? NSObject }.flatMap { readoutControls(in: $0) }
    }

    /// UIKit sizes a bar item's custom view by its constraints and follows
    /// them as they change. An item the bar inserts with its animation keeps
    /// the frame its view had then, so a frame would leave the item at the
    /// size it was made with.
    private func resize() {
        if width.constant != size.width { width.constant = size.width }
        if height.constant != size.height { height.constant = size.height }
        setNeedsLayout()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        reconcileEdge?()
        let slack = bounds.width - size.width, rtl = effectiveUserInterfaceLayoutDirection == .rightToLeft
        let x: CGFloat = switch edge {
        case .leading?: rtl ? slack : 0
        case .trailing?: rtl ? 0 : slack
        case nil: max(0, slack) / 2
        }
        let frame = CGRect(x: x, y: (bounds.height - size.height) / 2, width: size.width, height: size.height)
        if stand.frame != frame { stand.frame = frame }
        readout?.accessibilityFrameInContainerSpace = bounds
    }
}

/// The hosted items of every route's bar, by element.
final class BarHosted: LiftedNodes {
    unowned let navigation: NavigationHost
    var presenter: Presenter { navigation.presenter }
    init(navigation: NavigationHost) { self.navigation = navigation }

    private struct Hosted {
        let item: UIBarButtonItem
        let view: HostedItemView
        let parentID: UInt32
        weak var route: RouteController?
        var room: CGSize
        /// The name the overflow menu's entry was made from (`name`).
        var menu = ""
        /// Set when `refit` sees `inert` or `aria-hidden` flip before `refreshNames` runs.
        var nameOwed = false
        /// Whether it is a button that acts, with the press and spring loading below (LLP 1094.002 D5)
        var actionable = false
        var press: BarPress?
        var springInteraction: UISpringLoadedInteraction?
        var springIncarnation: UInt64 = 0
    }
    private var hosted: [UInt32: Hosted] = [:]
    /// The routes `projectAgain` projects once the batch is applied.
    private var owed: Set<ObjectIdentifier> = []
    /// Each parent's children as the tree last gave them, flat leaves
    /// included, while a child of it is lifted.
    private var homes: [UInt32: [UInt32]] = [:]

    /// The tallest a hosted item is: a bar item's height in the iOS 26 bar.
    static let height: CGFloat = 44

    /// The item for `i` on `c`'s bar, made once and kept, its element lifted
    /// into it.
    func item(_ i: HeaderShape.Item, in c: RouteController,
              stillCurrent: (@MainActor () -> Bool)? = nil) -> UIBarButtonItem {
        let node = presenter.views[i.id]
        if let entry = hosted[i.id], entry.view.node === node {
            hosted[i.id]?.route = c
            _ = style(i, stillCurrent: stillCurrent)
            return entry.item
        }
        release(i.id)
        guard let node, let parent = presenter.logicalParent(of: node.id).flatMap({ presenter.views[$0] }) else { return UIBarButtonItem() }
        if homes[parent.id] == nil { homes[parent.id] = presenter.flats.children(of: parent.id) ?? NodeView.committed(parent.container.subviews).map(\.id) }
        let view = HostedItemView(node: node, parent: parent)
        NodeView.containerMoves += 1
        view.stand.addSubview(node)
        NodeView.containerMoves -= 1
        presenter.flats.containerChanged(parent.id)
        let barItem = UIBarButtonItem(customView: view)
        let entry = Hosted(item: barItem, view: view, parentID: parent.id, route: c, room: room(in: c))
        hosted[i.id] = entry
        presenter.dragIn?.sync()
        _ = view.refit()
        presenter.owners.publish()
        _ = style(i, stillCurrent: stillCurrent)
        return entry.item
    }

    @discardableResult
    func style(_ i: HeaderShape.Item,
               stillCurrent: (@MainActor () -> Bool)? = nil) -> Bool {
        guard let entry = hosted[i.id] else { return true }
        let current = { MainActor.assumeIsolated { stillCurrent?() != false } }
        guard current() else { return false }
        entry.item.accessibilityIdentifier = i.testId
        guard current() else { return false }
        // Leave spring loading to the hosted view's own interaction, which a `springload="true"` button carries (LLP 1094.002 D5)
        entry.item.isSpringLoaded = false
        guard current() else { return false }
        hosted[i.id]?.actionable = i.actionable
        if i.actionable {
            // A hosted button that acts keeps what a bar button has: its `BarPress`, its pull-down
            // menu, the bar's glass (`hidesSharedBackground` stays false), its accessibility, and an
            // overflow `menuRepresentation` that acts (LLP 1094.002 D5).
            let label = i.label ?? (i.title.isEmpty ? nil : i.title)
            entry.item.accessibilityLabel = label
            guard current() else { return false }
            entry.item.isEnabled = !i.disabled
            guard current() else { return false }
            if i.disabled || i.accessibilityDisabled { entry.item.accessibilityTraits.insert(.notEnabled) }
            else { entry.item.accessibilityTraits.remove(.notEnabled) }
            guard current() else { return false }
            entry.item.accessibilityTraits.insert(.button)
            guard current() else { return false }
            if #available(iOS 26.0, *) {
                entry.item.hidesSharedBackground = false
                entry.item.sharesBackground = true
                guard current() else { return false }
            }
            let press = entry.press ?? BarPress(i.id, navigation)
            hosted[i.id]?.press = press
            if i.menu, let node = presenter.views[i.id] {
                let route = entry.route
                let menu = presenter.menus.pullDown(of: node, titled: i.menuTitle, bar: { [weak navigation = self.navigation, weak route] in
                    route?.navigationController.flatMap { navigation?.shownBar(of: $0) }
                })
                entry.item.menuRepresentation = menu
                guard current() else { return false }
                entry.item.preferredMenuElementOrder = MenuHost.order(i.menuOrder)
                guard current() else { return false }
            } else {
                let title = label ?? i.title
                let attrs: UIMenuElement.Attributes = i.disabled ? .disabled : []
                entry.item.menuRepresentation = title.isEmpty ? nil : UIAction(title: title, attributes: attrs) { [weak self] _ in
                    self?.activateHosted(id: i.id)
                }
                guard current() else { return false }
            }
            syncHostedSpringLoad(i)
            return current()
        }
        detachHostedSpringLoad(i.id)
        // A readout presses nothing: it is content on the bar, with no glass
        // (D4); a material it writes is its own. It also takes no part in the
        // bar's shared background: an item that shares one still draws it
        // while the item enters or leaves the bar, the square flash behind a
        // readout with none.
        if #available(iOS 26.0, *) {
            entry.item.hidesSharedBackground = true
            entry.item.sharesBackground = false
            guard current() else { return false }
        }
        name(i.id)
        return current()
    }

    private func syncHostedSpringLoad(_ i: HeaderShape.Item) {
        guard let entry = hosted[i.id], let node = presenter.views[i.id], i.springload else {
            detachHostedSpringLoad(i.id)
            return
        }
        if entry.springInteraction != nil, entry.springIncarnation != node.incarnation {
            // Recreate the interaction for another incarnation of the node (LLP 1094.002 D5)
            detachHostedSpringLoad(i.id)
        }
        hosted[i.id]?.springIncarnation = node.incarnation
        if hosted[i.id]?.springInteraction == nil {
            let behavior = HostedSpringLoadBehavior(host: self, id: i.id)
            let interaction = UISpringLoadedInteraction(interactionBehavior: behavior, interactionEffect: nil) { [weak self] interaction, context in
                self?.activateHostedSpringLoad(id: i.id, context: context, interaction: interaction)
            }
            entry.view.addInteraction(interaction)
            hosted[i.id]?.springInteraction = interaction
        }
    }

    private func detachHostedSpringLoad(_ id: UInt32) {
        guard let entry = hosted[id], let interaction = entry.springInteraction else { return }
        entry.view.removeInteraction(interaction)
        hosted[id]?.springInteraction = nil
    }

    /// Whether spring loading can open what the hosted button opens. A button whose menu-owning control
    /// owns a native `UIMenu` does not spring: UIKit opens it only from a touch on the control, and Exact
    /// paints no copy in its place (LLP 1094.002 D5).
    private func springsOpen(_ node: NodeView) -> Bool {
        guard !node.handlers.contains("press"), node.defaultLink == nil else { return true }
        return presenter.menus.hostedBarPresentation(of: node) != .menu
    }

    private func activateHosted(id: UInt32) {
        guard let entry = hosted[id], let node = presenter.views[id], !node.hiddenWhole else { return }
        if !node.handlers.contains("press"), node.defaultLink == nil {
            switch presenter.menus.hostedBarPresentation(of: node) {
            case .menu: return
            case .confirmation, .popover:
                _ = presenter.menus.openHostedBarMenu(node)
                return
            case .none: break
            }
        }
        if let press = entry.press { press.press() } else { presenter.press(id) }
    }

    func shouldAllowHostedSpringLoad(id: UInt32, context: UISpringLoadedInteractionContext? = nil, interaction: UISpringLoadedInteraction? = nil) -> Bool {
        guard let entry = hosted[id],
              (interaction == nil || entry.springInteraction === interaction),
              let node = presenter.views[id],
              node === entry.view.node,
              node.incarnation == entry.springIncarnation,
              node.props["springload"] == "true",
              !node.disabled, !node.formDisabled, !node.inert, springsOpen(node) else { return false }
        let point = context.flatMap { ctx in entry.view.window.map { ctx.location(in: $0) } }
        if let point {
            if let dragIn = presenter.dragIn {
                return dragIn.canSpringLoad(node, at: point)
            }
            return !node.handlers.contains("drop")
        }
        if node.handlers.contains("drop"), presenter.dragIn?.acceptsActiveDrag(on: node) != true { return false }
        return true
    }

    func activateHostedSpringLoad(id: UInt32, context: UISpringLoadedInteractionContext? = nil, interaction: UISpringLoadedInteraction? = nil) {
        guard shouldAllowHostedSpringLoad(id: id, context: context, interaction: interaction),
              let entry = hosted[id] else { return }
        ExactSession.personAct(at: entry.view) {
            self.activateHosted(id: id)
        }
    }

    /// Name the readout again: its stop in the bar, and its entry in UIKit's
    /// overflow menu, where a custom view shows nothing: a readout is there
    /// by its name, dimmed (D3), made again as the name changes. One
    /// VoiceOver finds no readout for in the bar (`aria-hidden`, say) has
    /// no entry: UIKit's menu has no row VoiceOver passes over.
    private func name(_ id: UInt32) {
        guard let entry = hosted[id] else { return }
        hosted[id]?.nameOwed = false
        let name = entry.view.updateReadout() ?? ""
        guard name != entry.menu else { return }
        hosted[id]?.menu = name
        entry.item.menuRepresentation = name.isEmpty ? nil : UIAction(title: name, attributes: .disabled) { _ in }
    }

    /// The room the bar gives a readout: a third of its width, so a leading
    /// and a trailing one leave a third for an inline title, and a bar
    /// item's height.
    private func room(in c: RouteController?) -> CGSize {
        // A bar not laid out yet has no width: the viewport's stands in.
        let bar = c?.navigationController?.navigationBar.bounds.width ?? 0
        let width = bar > 0 ? bar : presenter.viewport.bounds.width
        return CGSize(width: max(0, width / 3), height: Self.height)
    }

    /// `c`'s bar shows the hosted items `ids`: each other one of its own goes
    /// back, and a kept one is given its block again when the bar's width
    /// changed.
    func show(_ ids: [UInt32], in c: RouteController) {
        for (id, entry) in hosted where (entry.route === c || entry.route == nil) && !ids.contains(id) { release(id) }
        var moved = false
        for id in ids {
            guard let entry = hosted[id] else { continue }
            let room = room(in: c)
            if room != entry.room { hosted[id]?.room = room; moved = true }
        }
        refit(ids.compactMap { hosted[$0] })
        // The projection has made the native controls of what it lifted (`ControlHost.syncShown`).
        for id in ids where hosted[id]?.actionable != true { name(id) }
        if moved { presenter.owners.publish() }
    }

    /// Each item follows its element's laid-out size. One whose element gains
    /// or loses a size comes into or leaves its bar, which is projected again;
    /// leaving, it keeps a picture of the element. A bar whose item changed
    /// size is laid out again.
    private func refit(_ entries: [Hosted]) {
        for entry in entries {
            let showed = entry.view.shows
            let (sized, hiddenChanged) = entry.view.refit()
            if hiddenChanged, !entry.actionable { hosted[entry.view.node.id]?.nameOwed = true }
            guard sized else { continue }
            guard entry.view.shows != showed else {
                entry.route?.navigationController?.navigationBar.setNeedsLayout()
                continue
            }
            if showed { entry.view.keepPicture() } else { entry.view.dropPicture() }
            if let route = entry.route { projectAgain(route) }
        }
    }

    /// `route`'s bar, whose items changed with no change to its header, is
    /// projected again once the batch is applied, and its hatch runs after it
    /// as after any projection; a route that ends first is not.
    private func projectAgain(_ route: RouteController) {
        route.projectedSource = nil
        route.projectedFaces = nil
        route.projected = nil
        route.projectEpoch &+= 1
        let id = ObjectIdentifier(route)
        guard owed.insert(id).inserted else { return }
        let project = { [weak self, weak presenter = navigation.livePresenter, weak route] in
            guard let self, presenter != nil, owed.remove(id) != nil, let route, route.projectedSource == nil else { return }
            route.projected = nil // so the hatch runs after this projection, though one ran since (a call from `show`)
            navigation.projectBar(of: route)
        }
        // Outside a batch the caller is `show`, inside a projection: project once that one ends
        if presenter.applying { presenter.afterBatch(project) } else { DispatchQueue.main.async(execute: project) }
    }

    /// `c` has ended: its bar is not projected again.
    func ended(_ c: RouteController) { owed.remove(ObjectIdentifier(c)) }

    /// The blocks the hosted elements are laid out in: their content's size,
    /// at most the room the bar gives.
    var blocks: [UInt32: HostBlock] {
        hosted.mapValues { HostBlock(width: .fit($0.room.width), height: .fit($0.room.height)) }
    }

    /// Whether `view` is a hosted element or lies inside one.
    func hosts(_ view: UIView) -> Bool { hosted.values.contains { view.isDescendant(of: $0.view.stand) } }

    /// The element of `id` back in its parent, at its place, and its item gone.
    private func release(_ id: UInt32) {
        guard let entry = hosted.removeValue(forKey: id) else { return }
        if let interaction = entry.springInteraction { entry.view.removeInteraction(interaction) }
        let node = entry.view.node, parent = entry.view.stand.parent
        if node.superview === entry.view.stand {
            if let parent, presenter.views[parent.id] === parent, presenter.views[node.id] === node {
                putBack(node, into: parent)
                // A spinner in it is the page's again
                presenter.controls.barReadoutChanged()
            } else {
                node.removeFromSuperview()
            }
        }
        if !hosted.values.contains(where: { $0.parentID == entry.parentID }) { homes[entry.parentID] = nil }
        presenter.owners.publish()
    }

    func reset() {
        owed.removeAll()
        for id in hosted.keys { release(id) }
        homes.removeAll()
    }

    private func putBack(_ node: NodeView, into parent: NodeView) {
        NodeView.containerMoves += 1
        defer { NodeView.containerMoves -= 1 }
        let content = parent.container
        let ids = homes[parent.id] ?? []
        let there = Dictionary(NodeView.committed(content.subviews).map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let next = ids.firstIndex(of: node.id).flatMap { i in ids[(i + 1)...].lazy.compactMap { there[$0] }.first }
        if let next { content.insertSubview(node, belowSubview: next) } else { content.addSubview(node) }
        presenter.flats.containerChanged(parent.id)
    }

    // MARK: LiftedNodes

    func parent(of view: UIView) -> NodeView? { (view.superview as? HostedStand)?.parent }
    func pressBox(crossing view: UIView, from start: UIView) -> UIView? { parent(of: view) == nil ? nil : view }

    func holds(_ node: NodeView, under parent: NodeView) -> Bool {
        guard let entry = hosted[node.id] else { return false }
        return entry.view.node === node && node.superview === entry.view.stand && entry.view.stand.parent === parent
    }

    /// A children op on `parent`: its list is kept while a child of it is
    /// lifted, and a lifted element the op drops goes back first, so the op
    /// removes it by its own rules.
    func children(_ parent: NodeView, _ ids: [UInt32], _ want: [NodeView]) {
        guard homes[parent.id] != nil else { return }
        homes[parent.id] = ids
        for (id, entry) in hosted where entry.view.stand.parent === parent {
            let node = entry.view.node
            if want.contains(where: { $0 === node }) || presenter.isLeaving(node) { continue }
            release(id)
            // The bar takes its item out, though the header's items may read the same (the element moved in it)
            if let route = entry.route, (route.navigationItem.rightBarButtonItems ?? []).contains(entry.item) || (route.navigationItem.leftBarButtonItems ?? []).contains(entry.item) {
                projectAgain(route)
            }
        }
    }

    func lifted(from parent: NodeView) -> [NodeView] {
        hosted.values.compactMap { $0.view.stand.parent === parent ? $0.view.node : nil }
    }

    func recordedIDs(of parent: NodeView) -> [UInt32]? { homes[parent.id] }

    /// After a batch: each item follows its element's laid-out size.
    func place() { refit(Array(hosted.values)) }

    /// A presented opacity carried `node` across the alpha below which it holds no stop of its own
    /// (`HostedItemView.hidesStops`), which moves its words into or out of the readout the bar hosts it in, if
    /// any: that readout is named again now, as a batch of presented values alone (`applyPresentOnly`) or one
    /// that changes nothing the projection reads (`refreshNames`) names none.
    func faded(_ node: NodeView, alphaBefore: CGFloat) {
        guard !hosted.isEmpty, HostedItemView.hidesStops(alpha: alphaBefore) != HostedItemView.hidesStops(alpha: node.alpha),
              let view = sequence(first: node as UIView, next: \.superview).lazy.compactMap({ $0 as? HostedItemView }).first,
              let entry = hosted[view.node.id], entry.view === view, !entry.actionable else { return }
        name(view.node.id)
    }

    /// Refresh hosted items whose `inert` or `aria-hidden` state changed outside a batch
    /// (a sheet crossing its undimmed detent, presenting or closing).
    func refreshInert() {
        for id in hosted.keys {
            guard let entry = hosted[id], entry.view.syncHidden() else { continue }
            hosted[id]?.nameOwed = false
            if !entry.actionable { name(id) }
        }
    }

    /// Name each readout again once the batch is applied and its controls are made. A batch that changes
    /// nothing the projection reads (`onlyListRows`), which holds the readouts' header, skips naming unless an
    /// `aria-labelledby` reads words from elsewhere or a readout's inert/hidden state changed since the last
    /// pass; fades name directly (`faded`).
    func refreshNames(rowsOnly: Bool) {
        let all = !rowsOnly || !presenter.chrome.ids("accessibilityLabelledBy").isEmpty
        for id in hosted.keys {
            guard let entry = hosted[id] else { continue }
            let hiddenChanged = entry.view.syncHidden()
            let owed = entry.nameOwed
            if owed { hosted[id]?.nameOwed = false }
            if !entry.actionable, all || owed || hiddenChanged { name(id) }
        }
    }

    func focusChildren(of view: UIView) -> [UIView] { view.subviews }
    func accessibilityElements(of view: UIView) -> [Any]? { nil }
    func absoluteNodes(after view: UIView, in parent: UIView) -> [NodeView] { [] }
}

/// The navigation's lifted nodes: those beside the tab panels (LLP 1083.000
/// D4) and the hosted items of the bars.
final class LiftedPair: LiftedNodes {
    let first: any LiftedNodes, second: any LiftedNodes
    init(_ first: any LiftedNodes, _ second: any LiftedNodes) { (self.first, self.second) = (first, second) }
    func parent(of view: UIView) -> NodeView? { first.parent(of: view) ?? second.parent(of: view) }
    func pressBox(crossing view: UIView, from start: UIView) -> UIView? {
        first.pressBox(crossing: view, from: start) ?? second.pressBox(crossing: view, from: start)
    }
    func holds(_ node: NodeView, under parent: NodeView) -> Bool { first.holds(node, under: parent) || second.holds(node, under: parent) }
    func children(_ parent: NodeView, _ ids: [UInt32], _ want: [NodeView]) {
        first.children(parent, ids, want)
        second.children(parent, ids, want)
    }
    func lifted(from parent: NodeView) -> [NodeView] { first.lifted(from: parent) + second.lifted(from: parent) }
    func recordedIDs(of parent: NodeView) -> [UInt32]? { first.recordedIDs(of: parent) ?? second.recordedIDs(of: parent) }
    func place() { first.place(); second.place() }
    func focusChildren(of view: UIView) -> [UIView] { first.focusChildren(of: view) }
    func accessibilityElements(of view: UIView) -> [Any]? { first.accessibilityElements(of: view) ?? second.accessibilityElements(of: view) }
    func absoluteNodes(after view: UIView, in parent: UIView) -> [NodeView] { first.absoluteNodes(after: view, in: parent) + second.absoluteNodes(after: view, in: parent) }
}

private final class HostedSpringLoadBehavior: NSObject, UISpringLoadedInteractionBehavior {
    weak var host: BarHosted?
    let id: UInt32
    init(host: BarHosted, id: UInt32) { self.host = host; self.id = id }
    func shouldAllow(_ interaction: UISpringLoadedInteraction, with context: UISpringLoadedInteractionContext) -> Bool {
        host?.shouldAllowHostedSpringLoad(id: id, context: context, interaction: interaction) == true
    }
}
#endif
