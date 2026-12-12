// The drag-in capability on UIKit (LLP 1094.001 D4, LLP 1094.002 D1–D5, the
// roster's `drag_in`): a drag from another app, or from this one, dropped on a
// node that declares `drop`, and UIKit's spring loading (`UISpringLoadedInteraction`)
// on a control that declares `springload`. The core reaches it only through
// `DragInLink`.
//
// UIKit offers a drag only to the drop interactions on the views under it,
// and a route's, a sheet's or a popover's views are not under their
// presenter's root, though they are in its window. So each window has one
// interaction, which every presenter in it shares (`WindowDrops`), and each
// callback goes to the tracker of the presenter whose node is under the drag
// (`DropTarget`). A text field keeps UIKit's own text drop, which is deeper,
// unless its own node declares `drop`, which parks its text drop, or an
// enclosing node's written `dropAccept` claims files or `x-exact/*`, which takes
// the drop as the `UITextDropProposal`'s `.delegate` performer (LLP 1094.002 D2).
#if os(iOS)
import ExactKit
import UIKit
import UniformTypeIdentifiers

public enum ExactDragIn {
    public static func install() { DragInLink.installed = DragInHost() }
}

final class DragInHost: DragInCapability {
    func target(_ presenter: Presenter) -> DragInTarget { DropTarget(presenter) }
}

/// A window's one drop interaction, while a presenter in it hears a drag's
/// events or declares `springload`, or a drop session is active on it, since a
/// route that spring loading replaces may leave no presenter for a moment
/// (LLP 1094.002 D5). Each callback goes to the tracker that follows its
/// session, so a callback for another drag reaches none.
final class WindowDrops: NSObject, UIDropInteractionDelegate {
    private static let windows = NSMapTable<UIWindow, WindowDrops>.weakToStrongObjects()
    private weak var window: UIWindow?
    private let trackers = NSHashTable<DropTarget>.weakObjects()
    private lazy var interaction = UIDropInteraction(delegate: self)
    /// The drop session active over this window
    private(set) weak var currentActiveSession: UIDropSession?
    /// Whether `currentActiveSession` is inside the window: false once it exits, ends or drops, so that a route swap never revives it
    private var inWindow = false

    static func broadcastLocalItemsAdded(_ providers: [NSItemProvider], for own: OwnDrag) {
        let all = windows.objectEnumerator()?.allObjects as? [WindowDrops] ?? []
        for drops in all { drops.localItemsAdded(providers, for: own) }
    }

    static func of(_ window: UIWindow) -> WindowDrops {
        if let drops = windows.object(forKey: window) { return drops }
        let drops = WindowDrops()
        drops.window = window
        windows.setObject(drops, forKey: window)
        return drops
    }

    func join(_ tracker: DropTarget) {
        trackers.add(tracker)
        if let window, !window.interactions.contains(where: { $0 === interaction }) { window.addInteraction(interaction) }
        // Hand a drag still in the window after a route swap to the tracker that joins, at the next frame (LLP 1094.002 D5)
        if inWindow, let active = currentActiveSession, idle == nil, followers(of: active).isEmpty {
            (idle, idlePoint, idleOffer) = (active, lastPoint, lastOffer)
        }
        if idle != nil { moved() }
    }

    /// Hands a drag held in the window back to it before the tracker following it leaves
    /// in a route swap, so that the new route's tracker takes it up.
    func handoffIfFollowing(_ tracker: DropTarget) {
        guard inWindow, let active = currentActiveSession, tracker.follows(active) else { return }
        (idle, idlePoint, idleOffer) = (active, lastPoint, lastOffer)
    }

    func leave(_ tracker: DropTarget) {
        handoffIfFollowing(tracker)
        trackers.remove(tracker)
        // Keep the window's drop interaction while a drop session is active, through a route swap (LLP 1094.002 D5)
        if trackers.allObjects.isEmpty, currentActiveSession == nil { window?.removeInteraction(self.interaction) }
    }

    func dropInteraction(_ interaction: UIDropInteraction, canHandle session: UIDropSession) -> Bool {
        let handles = !session.items.isEmpty
        if handles { currentActiveSession = session }
        return handles
    }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidEnter session: UIDropSession) {
        currentActiveSession = session
        _ = report(session)
    }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidUpdate session: UIDropSession) -> UIDropProposal {
        currentActiveSession = session
        switch report(session) {
        case .copy: return UIDropProposal(operation: .copy)
        case .forbidden: return UIDropProposal(operation: .forbidden)
        case .cancel: return UIDropProposal(operation: .cancel)
        }
    }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidExit session: UIDropSession) {
        if currentActiveSession === session { inWindow = false }
        if idle === session { idle = nil }
        for tracker in followers(of: session) { tracker.exited(session, from: self) }
    }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidEnd session: UIDropSession) {
        if idle === session { idle = nil }
        if currentActiveSession === session {
            currentActiveSession = nil
            inWindow = false
            lastOffer = DropTarget.Offer()
        }
        for tracker in followers(of: session) { tracker.ended(session) }
        if trackers.allObjects.isEmpty, currentActiveSession == nil { window?.removeInteraction(self.interaction) }
    }

    /// Marks a drag as dropped, so that a route swap before `sessionDidEnd` cannot revive its last hover point
    func willPerform(_ session: UIDropSession) {
        if currentActiveSession === session { inWindow = false }
        if idle === session { idle = nil }
    }

    /// The presenter under the drop is found again at its point, with no
    /// handler run first, and takes it; only then does a tracker the drag
    /// left let it go, so no leave runs before the drop's target is taken.
    func dropInteraction(_ interaction: UIDropInteraction, performDrop session: UIDropSession) {
        willPerform(session)
        guard let window else { return }
        let point = session.location(in: window), under = tracker(at: point), departed = departing(session, to: under, at: point)
        if let under { under.perform(session, at: point) } else {
            // UIKit took the app's own drag where no presenter now is: it was not delivered (LLP 1094.000 D16)
            (session.localDragSession?.localContext as? OwnDrag)?.dropped(delivered: false)
        }
        departed()
    }

    /// The drag is over the window: the tracker of the presenter under it
    /// follows it, and one it left lets it go after its enters (HTML §6.11.5).
    /// It returns the drag's verdict there (LLP 1094.002 D3).
    func report(_ session: UIDropSession) -> DragAccept.Verdict {
        guard let window else { return .cancel }
        currentActiveSession = session
        inWindow = true
        let point = session.location(in: window), under = tracker(at: point), offer = DropTarget.Offer(session)
        // The verdict and every record, of the presenter under the drag and of those it left, are taken before any
        // handler runs (LLP 1094.000 D16, D18, LLP 1094.002 D3)
        let verdict: DragAccept.Verdict = under.map { $0.canFollow(session) ? $0.answer(at: point, offer) : .cancel } ?? .cancel
        let departed = departing(session, to: under, at: point)
        (lastPoint, lastOffer) = (point, offer)
        (idle, idlePoint, idleOffer) = (under == nil ? session : nil, point, offer)
        _ = under?.moved(session, at: point, from: self, offer: offer)
        departed()
        return verdict
    }

    /// A drag reported over no presenter of the window, kept until it leaves
    /// or ends, with its point and what it offers: a pass or a scroll that
    /// brings a presenter's node under it hands it to that presenter (LLP
    /// 1094.000 D18).
    private weak var idle: UIDropSession?
    private var idlePoint = CGPoint.zero
    private var idleOffer = DropTarget.Offer()
    private var lastPoint = CGPoint.zero
    private var lastOffer = DropTarget.Offer()

    /// Whether a presenter of the window looks again each frame at a drag held still (`DropTarget.hovers`)
    var hovers: Bool { trackers.allObjects.contains { $0.hovers } }

    /// A presenter of the window passed or scrolled: whichever tracker
    /// follows a drag looks again at the next frame, and a drag held still
    /// over no presenter is looked for at the next frame too.
    func moved() {
        for tracker in trackers.allObjects { tracker.wake() }
        guard idle != nil, idleLink == nil else { return }
        let target = OneShotLinkTarget { [weak self] in self?.refind() }
        let link = CADisplayLink(target: target, selector: #selector(OneShotLinkTarget.tick(_:)))
        link.add(to: .main, forMode: .common)
        idleLink = link
    }

    private var idleLink: CADisplayLink?

    /// Runs a scheduled look for a drag over no presenter at once, for tests
    @discardableResult
    func refindForTesting() -> Bool {
        guard idleLink != nil else { return false }
        refind()
        return true
    }

    /// The frame's look for a drag over no presenter: the one now under it
    /// follows it from this frame, with its cached offer, since nothing reads
    /// `UIDropSession.items` outside UIKit's callbacks.
    private func refind() {
        idleLink?.invalidate()
        idleLink = nil
        guard let session = idle, let under = tracker(at: idlePoint), under.canFollow(session) else { return }
        idle = nil
        under.takeUp(session, at: idlePoint, offer: idleOffer, reporter: ObjectIdentifier(self))
    }

    /// A tracker's look found another presenter under its still drag, which
    /// can follow it: that one follows it from this frame, with the
    /// tracker's cached offer and reporter, and the tracker lets it go after the
    /// new presenter's enters.
    func lookHandOff(_ session: UIDropSession, from tracker: DropTarget, to next: DropTarget, at point: CGPoint) {
        next.takeUp(session, at: point, offer: tracker.offer, reporter: tracker.reporterID, departed: departing(session, to: next, at: point))
    }

    func localItemsAdded(_ providers: [NSItemProvider], for own: OwnDrag) {
        if lastOffer.own === own { lastOffer.append(providers: providers, own: own) }
        if idleOffer.own === own { idleOffer.append(providers: providers, own: own) }
        for tracker in trackers.allObjects {
            tracker.appendLocalItems(providers, for: own)
        }
        moved()
    }

    /// A field's own text drop reports the drag to `tracker`, which follows
    /// it alone, as a report through the window's interaction does.
    func field(_ session: UIDropSession, to tracker: DropTarget, at point: CGPoint, from field: AnyObject, offer: DropTarget.Offer? = nil) {
        currentActiveSession = session
        inWindow = true
        if idle === session { idle = nil }
        let liveOffer = offer ?? DropTarget.Offer(session)
        (lastPoint, lastOffer) = (point, liveOffer)
        let departed = departing(session, to: tracker, at: point)
        _ = tracker.moved(session, at: point, from: field, offer: liveOffer)
        departed()
    }

    /// A field's own text drop took the drop at `point`, which UIKit sends
    /// the field under it, whichever presenter the last frame handed the
    /// drag to: the presenter under the point hears the release's enters,
    /// the trackers that followed the drag let it go, then the presenter's
    /// nodes hear their leaves, as one presenter's release sends them.
    func fieldDropped(_ session: UIDropSession, at point: CGPoint) {
        let under = tracker(at: point), departed = departing(session, to: under, at: point)
        if let under, under.canFollow(session) { under.untaken(session, at: point, departed: departed) } else { departed() }
    }

    /// `departing(_:to:at:)` for a field's drop that an enclosing node takes or that is invalidated
    func departOthers(_ session: UIDropSession, keeping tracker: DropTarget?, at point: CGPoint) -> () -> Void {
        departing(session, to: tracker, at: point)
    }

    /// The trackers but `tracker` that follow `session`, each with the
    /// records of the leaves it owes the drag taken now, at the drag's
    /// point, before any handler runs: the step returned lets them go.
    private func departing(_ session: UIDropSession, to tracker: DropTarget?, at point: CGPoint) -> () -> Void {
        let others = followers(of: session).filter { $0 !== tracker }.map { ($0, $0.leaving(at: point)) }
        return { for (other, records) in others { other.ended(session, records: records) } }
    }

    func tracker(at point: CGPoint) -> DropTarget? {
        window?.hitTest(point, with: nil).flatMap { hit in trackers.allObjects.first { $0.owns(hit) } }
    }

    /// The trackers that follow `session`: one, or two while a frame's look
    /// hands the drag from one to the other.
    func followers(of session: UIDropSession) -> [DropTarget] { trackers.allObjects.filter { $0.follows(session) } }
}

/// A presenter's drag tracker: the one drag it follows at a time, the nodes
/// under it, their events, its drop, its fields' `UITextDropDelegate`, and the
/// spring loading of its nodes outside grouped lists and bars (`SpringLoadIOS`).
final class DropTarget: NSObject, DragInTarget, UITextDropDelegate {
    private weak var presenter: Presenter?
    private(set) weak var drops: WindowDrops?
    lazy var springLoad: SpringLoadIOS? = presenter.map { SpringLoadIOS($0, target: self) }
    /// The agent's drag, a session of its own.
    private static let agent = NSObject()

    /// The drag followed, and the interaction or field that last reported
    /// it: an exit from another, late after a handoff, lets nothing go.
    private var session: ObjectIdentifier?
    private var reporter: ObjectIdentifier?
    /// The platform's drag followed, which a look hands to another presenter
    /// of the window that comes under it.
    private weak var followedSession: UIDropSession?
    /// The followed drag when a node of the app began it (LLP 1094.000 D16):
    /// its source's `dragstart` goes before this tracker's first event of it,
    /// and its `dragend` after the leaves this tracker owes it.
    private var own: OwnDrag?
    /// The nodes the drag is over that hear `dragenter` or `dragleave`,
    /// innermost first, and its last window point.
    private var entered: [Node] = []
    /// The `types` JSON of each entered node's visit, so that its `dragleave` carries them (LLP 1094.002 D7)
    private var visitTypes: [Node: String] = [:]
    private var sentEnters: [Node: DragEnterDelivery] = [:]
    private var last = CGPoint.zero
    /// Bumped by every report: an exit's clear is stale once the drag is
    /// reported again.
    private var turn = 0
    /// The nodes that took a drop still loading its items, each to its count of
    /// such drops; the drop's other nodes hear their leaves as it is taken
    /// (LLP 1094.002 D3). A newer drag's `dragenter` there is held (`held`) until
    /// those drops land, or until the newer drag drops, so a waiting drop's
    /// action cannot clear what the newer drag drew; the newer drag's leave
    /// cancels its held enter.
    private(set) var waiting: [Node: Int] = [:]
    private var held: Set<Node> = []
    /// Each field's own text drop while its node declares `drop` or is not editable,
    /// taken off it and kept here: UIKit answers `textDropInteraction` only while the
    /// interaction is on the field.
    private let parked = NSMapTable<UIView, UIInteraction>.weakToStrongObjects()
    /// LLP 1094.000 D18, LLP 1094.002 D2: what each node in the chain last heard of
    /// the drag on this visit, its `dragover` line with its `types`; the frame that
    /// looks again; what the drag offers, saved from the last report; whether a node
    /// here asks for that look (`sync`); and whether the drag's exit was reported,
    /// after which no look runs until it is reported again.
    private var heard: [Node: String] = [:]
    private var lookLink: CADisplayLink?
    private var lookTarget: OneShotLinkTarget?
    private(set) var offer = Offer()
    private(set) var hovers = false
    private var exiting = false
    /// The paths, text, link and custom items of the agent's drag held over the window
    private var agentPayload: [[UInt8]]?

    /// What a field's text drop proposed for a drag: UIKit's own insertion, an enclosing node's drop, or one whose node is gone (LLP 1094.002 D2)
    private struct FieldDropKey: Hashable {
        let session: ObjectIdentifier
        let field: ObjectIdentifier
    }
    private enum FieldProposal {
        case nativeField
        case ancestor(expectedId: UInt32, expectedIncarnation: UInt64, fieldNodeId: UInt32, fieldIncarnation: UInt64)
        case invalidatedDelegate
    }
    private final class WeakField {
        weak var view: UIView?
        init(_ view: UIView) { self.view = view }
    }
    private var fieldProposals: [FieldDropKey: FieldProposal] = [:]
    private var fieldRefs: [ObjectIdentifier: WeakField] = [:]
    private var loggedDropRuleProps: [UInt32: (String?, String?)] = [:]

    /// A node as it is now: a view the pool lends to another node is another.
    struct Node: Hashable {
        let id: UInt32, incarnation: UInt64
        init(id: UInt32, incarnation: UInt64) { self.id = id; self.incarnation = incarnation }
        init(_ view: NodeView) { id = view.id; incarnation = view.incarnation }
    }

    /// A leave owed, with the `typesJSON` of its node's visit
    struct LeaveRecord {
        let node: Node
        let line: String
        let typesJSON: String
        var enter: DragEnterDelivery? = nil
    }

    /// What a drag offers, read from its items in UIKit's report of it, as a frame's look runs outside one
    struct Offer {
        var items: [DragAccept.OfferItem] = []
        var types: [String] = []
        var typesJSON: String = "[]"
        var omittedCarries = false
        var textual = false
        var localProvenance = false
        var sourceAllowsCopy = true
        weak var own: OwnDrag?

        init(
            items: [DragAccept.OfferItem] = [],
            omittedCarries: Bool = false,
            textual: Bool = false,
            localProvenance: Bool = false,
            sourceAllowsCopy: Bool = true,
            own: OwnDrag? = nil
        ) {
            self.items = items
            self.types = DragAccept.offerTypes(items)
            self.typesJSON = DragAccept.typesJSON(self.types)
            self.omittedCarries = omittedCarries
            self.textual = textual
            self.localProvenance = localProvenance
            self.sourceAllowsCopy = sourceAllowsCopy
            self.own = own
        }

        init(_ session: UIDropSession, sourceAllowsCopy: Bool = true) {
            let providers = session.items.map(\.itemProvider)
            let own = session.localDragSession?.localContext as? OwnDrag
            let items = DropItems.offerItems(of: providers, own: own)
            self.items = items
            self.types = DragAccept.offerTypes(items)
            self.typesJSON = DragAccept.typesJSON(self.types)
            self.omittedCarries = providers.contains { DropItems.kind(of: $0) != .none }
            self.textual = providers.contains(where: Self.textual)
            self.localProvenance = own != nil
            self.sourceAllowsCopy = sourceAllowsCopy
            self.own = own
        }

        mutating func append(providers: [NSItemProvider], own: OwnDrag) {
            items += DropItems.offerItems(of: providers, own: own, start: items.count)
            if providers.contains(where: { DropItems.kind(of: $0) != .none }) { omittedCarries = true }
            if providers.contains(where: Self.textual) { textual = true }
            types = DragAccept.offerTypes(items)
            typesJSON = DragAccept.typesJSON(types)
        }

        func accepts(rule: DragAccept.DropAcceptRule, reject: [String]) -> Bool {
            if rule == .omitted { return omittedCarries }
            return DragAccept.offerAccepts(items, rule: rule, reject: reject, localProvenance: localProvenance)
        }

        /// Whether `rule`, an enclosing node's written `dropAccept`, claims files or
        /// `x-exact/*` in this offer, which then takes the drop from a field (LLP 1094.002 D2)
        func matchesFilesOrCustom(rule: DragAccept.DropAcceptRule, reject: [String]) -> Bool {
            guard case .tokens(let tokens) = rule else { return false }
            let filtered = tokens.filter { $0.isFilePredicate || $0.isCustom }
            guard !filtered.isEmpty else { return false }
            return DragAccept.offerAccepts(items, rule: .tokens(filtered), reject: reject, localProvenance: localProvenance)
        }

        /// Whether UIKit's text drop takes `provider`: text, or a link that is not a
        /// file, by its types outside `dev.exact.type.*`
        private static func textual(_ provider: NSItemProvider) -> Bool {
            let types = provider.registeredTypeIdentifiers
                .filter { !DragAccept.isReservedAppleCustomType($0) }
                .compactMap(UTType.init)
            return types.contains { $0.conforms(to: .text) }
                || types.contains { $0.conforms(to: .url) } && !types.contains { $0.conforms(to: .fileURL) }
        }
    }

    init(_ presenter: Presenter) {
        self.presenter = presenter
        super.init()
    }

    deinit { lookLink?.invalidate() }

    func reset() {
        lookEnded()
        entered = []
        visitTypes = [:]
        sentEnters = [:]
        waiting = [:]
        held = []
        session = nil
        reporter = nil
        followedSession = nil
        // Invalidate each `.ancestor` proposal rather than drop it: the field's release, exit or end consumes it (LLP 1094.002 D2)
        for (key, state) in fieldProposals {
            if case .ancestor = state { fieldProposals[key] = .invalidatedDelegate }
        }
        springLoad?.reset()
        loggedDropRuleProps.removeAll()
        unfollowOwn()
    }

    /// The window's interaction follows the drag while a node here hears its
    /// events or declares `springload`; with none, the window takes it off
    /// only once no drop session is active there (LLP 1094.002 D5).
    func sync() {
        guard let presenter else { return }
        logDropRuleRefusals(in: presenter)
        validateFieldProposals(in: presenter)
        springLoad?.sync()
        let chrome = presenter.chrome
        let hasSpringLoad = !chrome.ids("springload").isEmpty
        let listens = !chrome.dropHandlerIDs.isEmpty || hasSpringLoad
        // Look again at a drag held still while a node hears `dragover` or its answer to the drag can change (LLP 1094.002 D2)
        hovers = listens && (!chrome.dragoverHandlerIDs.isEmpty
            || !chrome.ids("dropAccept").isEmpty
            || !chrome.ids("dropReject").isEmpty
            || hasSpringLoad)
        let window = listens ? presenter.viewport.window.map(WindowDrops.of) : nil
        if window !== drops {
            drops?.handoffIfFollowing(self)
            if drops != nil { finish() }
            drops?.leave(self)
            drops = window
            window?.join(self)
        }
        guard listens else {
            if parked.count > 0 {
                for f in (parked.keyEnumerator().allObjects as? [UIView] ?? []) {
                    if let own = parked.object(forKey: f) { f.addInteraction(own); parked.removeObject(forKey: f) }
                }
            }
            return
        }
        owe()
        drops?.moved()
        for view in presenter.views.values {
            for field in [view.field as (UIView & UITextDroppable)?, view.textArea].compactMap({ $0 }) {
                field.textDropDelegate = self
                let park = view.handlers.contains("drop") || Self.editable(view) !== field
                if park, let own = field.textDropInteraction {
                    fieldInvalidated(field); field.removeInteraction(own); parked.setObject(own, forKey: field)
                } else if !park, let own = parked.object(forKey: field) {
                    field.addInteraction(own); parked.removeObject(forKey: field)
                }
            }
        }
    }

    func owns(_ interaction: UIInteraction, on view: UIView) -> Bool {
        springLoad?.owns(interaction, on: view) == true
    }

    func owns(_ recognizer: UIGestureRecognizer, on view: UIView) -> Bool {
        springLoad?.owns(recognizer, on: view) == true
    }

    func parked(_ view: NodeView) {
        springLoad?.parked(view)
        if let field = view.field { fieldInvalidated(field) }
        if let textArea = view.textArea { fieldInvalidated(textArea) }
    }

    func dropped(_ view: NodeView) {
        springLoad?.dropped(view)
        if let field = view.field { fieldInvalidated(field) }
        if let textArea = view.textArea { fieldInvalidated(textArea) }
    }

    func fieldInvalidated(_ field: UIView) {
        let fieldId = ObjectIdentifier(field)
        for (key, state) in fieldProposals where key.field == fieldId {
            if case .ancestor = state { fieldProposals[key] = .invalidatedDelegate }
        }
    }

    private func logDropRuleRefusals(in presenter: Presenter) {
        let acceptIDs = presenter.chrome.ids("dropAccept")
        let rejectIDs = presenter.chrome.ids("dropReject")
        if acceptIDs.isEmpty && rejectIDs.isEmpty {
            if !loggedDropRuleProps.isEmpty { loggedDropRuleProps.removeAll(keepingCapacity: true) }
            return
        }
        let ids = acceptIDs.union(rejectIDs)
        if !loggedDropRuleProps.isEmpty { loggedDropRuleProps = loggedDropRuleProps.filter { ids.contains($0.key) && presenter.views[$0.key] != nil } }
        for id in ids {
            guard let view = presenter.views[id] else { continue }
            let pair = (view.props["dropAccept"], view.props["dropReject"])
            guard pair.0 != nil || pair.1 != nil else { loggedDropRuleProps[id] = nil; continue }
            let prev = loggedDropRuleProps[id]
            guard prev?.0 != pair.0 || prev?.1 != pair.1 else { continue }
            loggedDropRuleProps[id] = pair
            for refusal in DragAccept.rule(of: view.props).refusals { presenter.session?.log(refusal) }
        }
    }

    private func validateFieldProposals(in presenter: Presenter) {
        for (key, state) in fieldProposals {
            guard case .ancestor(_, _, let fieldNodeId, let fieldIncarnation) = state else { continue }
            let fieldView = fieldRefs[key.field]?.view
            let owner = presenter.views[fieldNodeId]
            let valid = fieldView != nil && owner != nil && owner!.incarnation == fieldIncarnation
                && (owner!.field === fieldView || owner!.textArea === fieldView)
            if !valid { fieldProposals[key] = .invalidatedDelegate }
        }
    }

    /// A scroll moved what may be under a drag held still: each of its
    /// frames looks again (LLP 1094.000 D18).
    func scrolled() {
        owe()
        drops?.moved()
    }

    func localItemsAdded(_ providers: [NSItemProvider], for own: OwnDrag) {
        WindowDrops.broadcastLocalItemsAdded(providers, for: own)
        if drops == nil { appendLocalItems(providers, for: own) }
    }

    func appendLocalItems(_ providers: [NSItemProvider], for own: OwnDrag) {
        guard offer.own === own else { return }
        offer.append(providers: providers, own: own)
        // Give the visits under way the `types` of the gathered items
        for node in entered { visitTypes[node] = offer.typesJSON }
        owe()
    }

    /// Whether the active drag's live verdict on `node` is copy, or `node` declares no `drop` (LLP 1094.002 D5, D7)
    func acceptsActiveDrag(on node: NodeView) -> Bool {
        guard let presenter, presenter.views[node.id] === node else { return false }
        guard node.handlers.contains("drop") else { return true }
        guard !node.inert, !node.disabled else { return false }
        let liveOffer: Offer
        if let active = drops?.currentActiveSession ?? followedSession {
            liveOffer = Offer(active)
        } else if session != nil {
            liveOffer = offer
        } else {
            return false
        }
        let (rule, reject, _) = DragAccept.rule(of: node.props)
        let accepts = liveOffer.accepts(rule: rule, reject: reject)
        let selfHover = liveOffer.own?.containsSource(
            presenterId: ObjectIdentifier(presenter),
            nodeId: node.id,
            incarnation: node.incarnation
        ) == true
        return DragAccept.computeVerdict(
            hasDrop: true,
            sourceAllowsCopy: liveOffer.sourceAllowsCopy,
            fieldKeepsNative: false,
            isOwnSourceSelfHover: selfHover,
            accepts: accepts
        ) == .copy
    }

    /// Whether `node` may spring-load at `windowPoint` (`DragInTarget`, LLP 1094.002 D5)
    func canSpringLoad(_ node: NodeView, at windowPoint: CGPoint) -> Bool {
        guard let presenter, presenter.views[node.id] === node,
              node.props["springload"] == "true", !node.disabled, !node.inert,
              let hit = presenter.viewport.window?.hitTest(windowPoint, with: nil) else { return false }
        let authored = authoredForDrag(from: hit).filter { $0.presenter === presenter }
        guard let idx = authored.firstIndex(where: { $0 === node }) else { return false }
        for closer in authored[..<idx] where !closer.disabled && !closer.inert {
            if closer.props["springload"] == "true" || closer.handlers.contains("drop") { return false }
        }
        let liveOffer: Offer?
        if let active = drops?.currentActiveSession ?? followedSession {
            liveOffer = Offer(active)
        } else if session != nil {
            liveOffer = offer
        } else {
            liveOffer = nil
        }
        if node.handlers.contains("drop") {
            guard let liveOffer else { return false }
            let resolved = resolve(at: windowPoint, offer: liveOffer)
            return resolved.verdict == .copy && resolved.winner === node
        }
        if let liveOffer, resolve(at: windowPoint, offer: liveOffer).fieldKeepsNative { return false }
        return true
    }

    private func authoredForDrag(from hit: UIView) -> [NodeView] {
        guard let presenter else { return [] }
        if let rowNode = presenter.groupedLists?.rowNode(at: hit) {
            return [rowNode] + presenter.authoredNodes(from: rowNode).dropFirst()
        }
        return presenter.authoredNodes(from: hit)
    }

    /// Whether the view a drag is over is this presenter's.
    func owns(_ hit: UIView) -> Bool { presenter.map { authoredForDrag(from: hit).first?.presenter === $0 } ?? false }

    func follows(_ session: UIDropSession) -> Bool { self.session == ObjectIdentifier(session) }

    /// Whether this tracker would follow `session`: it follows no other drag.
    func canFollow(_ session: UIDropSession) -> Bool { self.session == nil || follows(session) }

    // MARK: VoiceOver drop point descriptors (LLP 1094.002 D3)

    /// The drop point VoiceOver offers on `view` (LLP 1094.002 D3): the first of the node's center and
    /// a 4×4 grid over it that takes the drop; `nil` leaves UIKit's own, and an empty list hides it.
    func dropPoints(of view: NodeView) -> [UIAccessibilityLocationDescriptor]? {
        guard let presenter else { return nil }
        let authored = presenter.authoredNodes(from: view)
        guard let node = authored.first(where: { !$0.inert && !$0.disabled && $0.handlers.contains("drop") }) else {
            if Self.editable(view) != nil && !view.handlers.contains("drop") { return nil }
            return authored.contains(where: { $0.handlers.contains("drop") }) ? [] : nil
        }
        let isDescendantField = Self.editable(view) != nil && view !== node
        let activeSession = drops?.currentActiveSession ?? followedSession

        if let activeSession {
            let liveOffer = Offer(activeSession)
            if isDescendantField {
                let center = view.convert(CGPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
                if resolve(at: center, offer: liveOffer).fieldKeepsNative { return nil }
            }
            guard let point = candidatePoints(in: node).first(where: { local in
                let resolved = resolve(at: node.convert(local, to: nil), offer: liveOffer)
                return resolved.verdict == .copy && resolved.winner === node
            }) else { return [] }
            return [UIAccessibilityLocationDescriptor(name: node.accessibleName, point: point, in: node)]
        }

        let (rule, _, _) = DragAccept.rule(of: node.props)
        if isDescendantField, !rule.explicitTakesFilesOrCustom { return nil }
        guard rule != .none else { return [] }
        guard let point = candidatePoints(in: node).first(where: { local in
            reachesPreSession(node, rule: rule, at: node.convert(local, to: nil))
        }) else { return [] }
        return [UIAccessibilityLocationDescriptor(name: node.accessibleName, point: point, in: node)]
    }

    private func candidatePoints(in node: NodeView) -> [CGPoint] {
        let box = node.bounds, parts = 4
        return [CGPoint(x: box.midX, y: box.midY)] + (0..<(parts * parts)).map { i in
            CGPoint(
                x: box.minX + box.width * (CGFloat(i % parts) + 0.5) / CGFloat(parts),
                y: box.minY + box.height * (CGFloat(i / parts) + 0.5) / CGFloat(parts)
            )
        }
    }

    private func reachesPreSession(_ node: NodeView, rule: DragAccept.DropAcceptRule, at point: CGPoint) -> Bool {
        let found = nodes(at: point)
        guard found.target === node else { return false }
        if found.fieldOwner == nil || found.fieldOwner === node { return true }
        return rule.explicitTakesFilesOrCustom
    }

    // MARK: Reports of the drag (the window's interaction, a field's text drop)

    /// `session` is at window point `point`, as `source` reports, offering
    /// `offer`: followed if no other drag is. Returns its verdict there.
    @discardableResult
    func moved(_ session: UIDropSession, at point: CGPoint, from source: AnyObject, offer: Offer) -> DragAccept.Verdict {
        guard canFollow(session) else { return .cancel }
        follow(session, offer: offer, reporter: ObjectIdentifier(source))
        // The verdict and records are taken before any handler runs, the source's `dragstart` among them.
        let resolved = resolve(at: point, offer: offer)
        let chain = Self.records(resolved.chain, at: point)
        followOwn(session)
        update(records: chain, at: point)
        for node in entered { visitTypes[node] = offer.typesJSON }
        heardLanded(at: point, records: Dictionary(chain, uniquingKeysWith: { first, _ in first }))
        owe()
        return resolved.verdict
    }

    /// A frame's look found `session`, which this tracker can follow, under
    /// it at `point`: followed from here with its fresh offer and reporter,
    /// its enters and its `dragover`s heard at this frame, and `departed`
    /// between them.
    func takeUp(_ session: UIDropSession, at point: CGPoint, offer: Offer, reporter: ObjectIdentifier?, departed: () -> Void = {}) {
        follow(session, offer: offer, reporter: reporter)
        followOwn(session)
        hover(at: point, departed: departed)
    }

    private func follow(_ session: UIDropSession, offer: Offer, reporter: ObjectIdentifier?) {
        self.session = ObjectIdentifier(session)
        self.reporter = reporter
        followedSession = session
        self.offer = offer
        turn &+= 1
        exiting = false
    }

    func answer(at point: CGPoint, _ offer: Offer) -> DragAccept.Verdict {
        resolve(at: point, offer: offer).verdict
    }

    func leaving(at point: CGPoint) -> [Node: LeaveRecord] {
        Dictionary(entered.compactMap { node in
            view(node).map {
                (node, LeaveRecord(node: node, line: Self.line($0, point), typesJSON: visitTypes[node] ?? offer.typesJSON))
            }
        }, uniquingKeysWith: { first, _ in first })
    }

    /// The window the drag is over asks for a look: something moved under it
    /// in another presenter there.
    func wake() { owe() }

    /// The interaction or field that last reported the drag, which a hand-off
    /// keeps.
    var reporterID: ObjectIdentifier? { reporter }

    /// The drag left `source`'s view: what is under its last point lets go on
    /// the next turn, unless it is reported first.
    func exited(_ session: UIDropSession, from source: AnyObject) {
        guard self.session == ObjectIdentifier(session), reporter == ObjectIdentifier(source) else { return }
        turn &+= 1
        exiting = true
        lookLink?.invalidate()
        lookLink = nil
        let mine = turn
        DispatchQueue.main.async { [weak self] in
            guard let self, self.turn == mine else { return }
            self.finish()
        }
    }

    /// The drag ended without dropping here: every node it was over leaves,
    /// with its record as `records` took it.
    func ended(_ session: UIDropSession, records: [Node: LeaveRecord] = [:]) {
        guard follows(session) else { return }
        finish(records: records)
    }

    /// The drop of `session` at `point` through `WindowDrops.performDrop:`.
    func perform(_ session: UIDropSession, at point: CGPoint) {
        performClaimed(session, at: point, expected: nil)
    }

    /// The release that `WindowDrops.performDrop:` and a field's `willPerformDrop:` for an
    /// enclosing node share. For the field, `expected` is the node its `.ancestor` proposal
    /// named, and the drop is delivered only while that incarnation of it still wins.
    private func performClaimed(_ session: UIDropSession, at point: CGPoint, expected: Node?) {
        let own = session.localDragSession?.localContext as? OwnDrag
        guard self.session == nil || self.session == ObjectIdentifier(session), let presenter else {
            own?.dropped(delivered: false)
            return
        }
        let liveOffer = Offer(session)
        self.session = ObjectIdentifier(session)
        self.followedSession = session
        self.offer = liveOffer
        guard let release = release(at: point, offer: liveOffer, expected: expected, first: { self.followOwn(session) }) else {
            own?.dropped(delivered: false)
            return
        }
        // Hold the taker in `waiting` and start every admitted load before any other node's `dragleave` runs (LLP 1094.002 D3)
        waits([release.target])
        own?.loads()
        DropItems.read(
            session.items.map(\.itemProvider),
            rule: release.rule,
            reject: release.reject,
            log: { [weak presenter] in presenter?.session?.log($0) }
        ) { [weak self] files, text, url, items, folder in
            own?.starting()
            guard let self else { own?.landed(delivered: false); return }
            // Check again that the taker lives as the loads settle (LLP 1094.002 D3)
            let appSession = presenter.session
            let live = self.takes(release.target)
            if live, let appSession, !files.isEmpty { PastedImages.held(folder, by: appSession) }
            else { try? FileManager.default.removeItem(at: folder) }
            let docs = live ? files.compactMap { appSession?.mintHanded($0, "drop") } : []
            let settled: (Bool) -> Void = { [weak self] delivered in
                defer { own?.landed(delivered: delivered) }
                // Send the taker its `dragleave` when the drop failed and its incarnation is still mounted
                if !delivered, self?.view(release.target) != nil, let takerLeave = release.takerLeave { self?.leave([takerLeave]) }
                self?.lands([release.target])
            }
            guard live else { return settled(false) }
            self.deliver(docs, text, url, types: release.types, items: items, to: release.target, line: release.line, settled: settled)
        }
        if !release.others.isEmpty {
            own?.starting()
            leave(release.others)
        }
    }

    private func followOwn(_ session: UIDropSession) {
        guard let own = session.localDragSession?.localContext as? OwnDrag else { return }
        guard self.own !== own else { return }
        unfollowOwn()
        self.own = own
        let key = ObjectIdentifier(session)
        own.owes({ [weak self] in if self?.session == key { self?.finish() } }, by: self)
    }

    private func unfollowOwn() {
        own?.owes(nil, by: self)
        own = nil
    }

    // MARK: A field's own text drop (`UITextDropDelegate`, LLP 1094.002 D2)

    private func fieldOwnerNode(of field: UIView) -> NodeView? {
        presenter?.views.values.first { $0.field === field || $0.textArea === field }
    }

    func textDroppableView(_ textDroppableView: UIView & UITextDroppable, proposalForDrop drop: UITextDropRequest) -> UITextDropProposal {
        let dropSession = drop.dropSession
        let key = FieldDropKey(session: ObjectIdentifier(dropSession), field: ObjectIdentifier(textDroppableView))
        // Keep an invalidated proposal until the field's release, exit or end consumes it (LLP 1094.002 D2)
        if case .invalidatedDelegate = fieldProposals[key] {
            let refused = UITextDropProposal(operation: .cancel)
            refused.dropPerformer = .delegate
            refused.useFastSameViewOperations = false
            refused.isPrecise = false
            return refused
        }
        let point = location(dropSession)
        let liveOffer = Offer(dropSession)
        let resolved = resolve(at: point, offer: liveOffer)
        if let fieldNode = fieldOwnerNode(of: textDroppableView),
           let winner = resolved.winner,
           winner !== fieldNode {
            let (rule, reject, _) = DragAccept.rule(of: winner.props)
            if liveOffer.matchesFilesOrCustom(rule: rule, reject: reject) {
                fieldProposals[key] = .ancestor(
                    expectedId: winner.id,
                    expectedIncarnation: winner.incarnation,
                    fieldNodeId: fieldNode.id,
                    fieldIncarnation: fieldNode.incarnation
                )
                fieldRefs[ObjectIdentifier(textDroppableView)] = WeakField(textDroppableView)
                let proposal = UITextDropProposal(operation: .copy)
                proposal.dropPerformer = .delegate
                proposal.useFastSameViewOperations = false
                proposal.isPrecise = false
                return proposal
            }
        }
        fieldProposals[key] = .nativeField
        return drop.suggestedProposal
    }

    func textDroppableView(_ textDroppableView: UIView & UITextDroppable, dropSessionDidEnter session: UIDropSession) {
        fieldMoved(session, textDroppableView)
    }

    func textDroppableView(_ textDroppableView: UIView & UITextDroppable, dropSessionDidUpdate session: UIDropSession) {
        fieldMoved(session, textDroppableView)
    }

    private func fieldMoved(_ session: UIDropSession, _ field: UIView) {
        let liveOffer = Offer(session)
        if let drops { drops.field(session, to: self, at: location(session), from: field, offer: liveOffer) } else {
            _ = moved(session, at: location(session), from: field, offer: liveOffer)
        }
    }

    func textDroppableView(_ textDroppableView: UIView & UITextDroppable, dropSessionDidExit session: UIDropSession) {
        removeFieldProposal(session: session, field: textDroppableView)
        for tracker in drops?.followers(of: session) ?? [self] { tracker.exited(session, from: textDroppableView) }
    }

    func textDroppableView(_ textDroppableView: UIView & UITextDroppable, dropSessionDidEnd session: UIDropSession) {
        removeFieldProposal(session: session, field: textDroppableView)
        for tracker in drops?.followers(of: session) ?? [self] { tracker.ended(session) }
    }

    private func removeFieldProposal(session: UIDropSession, field: UIView) {
        let fieldId = ObjectIdentifier(field)
        fieldProposals.removeValue(forKey: FieldDropKey(session: ObjectIdentifier(session), field: fieldId))
        if !fieldProposals.keys.contains(where: { $0.field == fieldId }) {
            fieldRefs.removeValue(forKey: fieldId)
        }
    }

    /// UIKit calls this for the `.view` and the `.delegate` performer alike (LLP 1094.002 D2). Under a native
    /// proposal, or none, UIKit inserts the text once and `fieldDropped` or `untaken` ends the drag. Under an
    /// invalidated proposal, or one whose field's node changed, nothing is delivered and only the leaves owed
    /// are sent. Under a live `.ancestor` proposal, `performClaimed` delivers to the node it named, every
    /// admitted load started before this returns.
    func textDroppableView(_ textDroppableView: UIView & UITextDroppable, willPerformDrop drop: UITextDropRequest) {
        let dropped = drop.dropSession
        drops?.willPerform(dropped)
        let point = location(dropped)
        let fieldId = ObjectIdentifier(textDroppableView)
        let state = fieldProposals.removeValue(forKey: FieldDropKey(session: ObjectIdentifier(dropped), field: fieldId))
        if !fieldProposals.keys.contains(where: { $0.field == fieldId }) {
            fieldRefs.removeValue(forKey: fieldId)
        }

        switch state {
        case nil, .nativeField:
            if let drops { drops.fieldDropped(dropped, at: point) } else if follows(dropped) { untaken(at: point) }
        case .invalidatedDelegate:
            let departed = drops?.departOthers(dropped, keeping: self, at: point) ?? {}
            if follows(dropped) { finish() }
            departed()
            (dropped.localDragSession?.localContext as? OwnDrag)?.dropped(delivered: false)
        case .ancestor(let expectedId, let expectedIncarnation, let fieldNodeId, let fieldIncarnation):
            let currentOwner = presenter?.views[fieldNodeId]
            let fieldValid = currentOwner != nil && currentOwner!.incarnation == fieldIncarnation
                && (currentOwner!.field === textDroppableView || currentOwner!.textArea === textDroppableView)
            guard fieldValid else {
                let departed = drops?.departOthers(dropped, keeping: self, at: point) ?? {}
                if follows(dropped) { finish() }
                departed()
                (dropped.localDragSession?.localContext as? OwnDrag)?.dropped(delivered: false)
                return
            }
            let departed = drops?.departOthers(dropped, keeping: self, at: point) ?? {}
            performClaimed(dropped, at: point, expected: Node(id: expectedId, incarnation: expectedIncarnation))
            departed()
        }
    }

    func untaken(_ session: UIDropSession, at point: CGPoint, departed: () -> Void) {
        follow(session, offer: Offer(session), reporter: reporter)
        followOwn(session)
        untaken(at: point, departed: departed)
    }

    private func untaken(at point: CGPoint, departed: () -> Void = {}) {
        lookEnded()
        exiting = true
        let resolved = resolve(at: point, offer: offer)
        let chain = Self.records(resolved.chain, at: point)
        let leaveRecords = Dictionary(chain.map { node, line in
            (node, LeaveRecord(node: node, line: line, typesJSON: visitTypes[node] ?? offer.typesJSON))
        }, uniquingKeysWith: { first, _ in first })
        update(records: chain, at: point)
        heardHeld(at: point, records: Dictionary(chain, uniquingKeysWith: { first, _ in first }))
        departed()
        finish(records: leaveRecords)
    }

    private func location(_ session: UIDropSession) -> CGPoint {
        guard let window = presenter?.viewport.window else { return .zero }
        return session.location(in: window)
    }

    // MARK: The agent's drag (`tap <target> drop|dragenter|dragleave`, D6)

    func agentDrag(_ req: [String: Any], over view: NodeView) -> [String: Any] {
        let agent = ObjectIdentifier(Self.agent)
        guard session == nil || session == agent else { return ["error": "a drag from another app is over the window; let it end first"] }
        if req["dragleave"] != nil {
            if session == agent { finish() }
            return ["tapped": Int(view.id), "dragleave": true, "delivery": "presenter"]
        }
        let kind = req["drop"] != nil ? "drop" : "dragenter"
        let paths = req[kind] as? [String] ?? []
        let text = req["text"] as? String ?? ""
        let url = req["url"] as? String ?? ""
        // Keep each entry in its place, valid or not, as a native item whose value fails
        // validation keeps its index (LLP 1094.002 D1)
        var customEntries: [(type: String, data: String)] = []
        guard let rawItems = (req["items"] ?? [[String: Any]]()) as? [[String: Any]] else {
            return ["malformed": true, "error": "\(kind): items is a list of type and value pairs"]
        }
        for entry in rawItems {
            guard let ty = entry["type"] as? String, let data = entry["data"] as? String else {
                return ["malformed": true, "error": "\(kind): each --item needs a type and a value"]
            }
            customEntries.append((ty, data))
        }
        let payload = DragAccept.agentOffer(paths: paths, text: text, url: url, items: customEntries)
        // The held drag's leaves can rebind the view to another node, which the new offer did not aim at
        let incarnation = view.incarnation
        if session == agent, agentPayload != payload { finish() }
        guard view.incarnation == incarnation else { return ["error": "view \(view.id) was replaced as the held drag left it"] }
        guard let window = view.window else { return ["error": "view \(view.id) is not on screen"] }
        let at = (req["at"] as? [Double]).flatMap { $0.count == 2 ? CGPoint(x: $0[0], y: $0[1]) : nil }
        let point = view.convert(at ?? CGPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
        guard !paths.isEmpty || !text.isEmpty || !url.isEmpty || !customEntries.isEmpty else {
            return ["malformed": true, "error": "\(kind): expected the dropped paths, --item, --text or --url"]
        }
        for path in paths {
            var folder: ObjCBool = false
            guard FileManager.default.fileExists(atPath: path, isDirectory: &folder), !folder.boolValue else {
                return ["error": "\(kind): \(path) is not a file; iOS drops files, not folders"]
            }
        }
        guard let hit = window.hitTest(point, with: nil), authoredForDrag(from: hit).contains(where: { $0 === view }) else {
            return ["error": "view \(view.id) is covered at that point: a drag there reaches what is over it"]
        }

        // Offer what another app's drag of these files, words and custom entries would: a file's types by
        // its extension, and its name only at the drop, as UIKit gives it
        let pathMimes: [[String]] = paths.map { path in
            let ext = (path as NSString).pathExtension
            return ext.isEmpty ? [] : (UTType(filenameExtension: ext).map { DropItems.mimes(for: $0.identifier) } ?? [])
        }
        var offerItems = pathMimes.map { DragAccept.OfferItem(hasFile: true, fileMimes: $0, unknownFileName: true) }
        if !text.isEmpty || !url.isEmpty {
            offerItems.append(DragAccept.OfferItem(hasText: !text.isEmpty, hasUrl: !url.isEmpty))
        }
        let customBase = offerItems.count
        for (idx, entry) in customEntries.enumerated() {
            let physical = customBase + idx
            let advertised = physical < DragAccept.maxDropCustomItems && DragAccept.isValidCustomType(entry.type)
            offerItems.append(DragAccept.OfferItem(customTypes: advertised ? [entry.type] : []))
        }
        let agentOffer = Offer(
            items: offerItems,
            omittedCarries: !paths.isEmpty || !text.isEmpty || !url.isEmpty,
            textual: !text.isEmpty || !url.isEmpty,
            localProvenance: false,
            sourceAllowsCopy: true
        )

        session = agent
        agentPayload = payload
        offer = agentOffer
        turn &+= 1
        exiting = false
        let resolved = resolve(at: point, offer: agentOffer)
        if kind == "dragenter" {
            update(resolved.chain, at: point)
            look()
            return ["tapped": Int(view.id), "dragenter": paths.count, "delivery": "presenter"]
        }
        let byField = resolved.fieldKeepsNative
        guard resolved.verdict == .copy, resolved.winner != nil, !byField else {
            untaken(at: point)
            if byField {
                return ["error": "drop: the field under the point inserts the drag's text and links itself (LLP 1094.001 D2, D4), which the agent's drop does not: drop on the node's own box, or declare `drop` on the field"]
            }
            if resolved.target == nil {
                return ["error": "view \(view.id) takes no drop: nothing under it declares `drop`"]
            }
            return ["error": "drop: refused: target view \(resolved.target!.id) refused the drag", "refused": true]
        }
        guard let release = release(at: point, offer: agentOffer, expected: nil) else {
            return ["error": "drop: refused: target refused the drag", "refused": true]
        }
        let live = takes(release.target)
        var docs: [String] = []
        if live, release.rule.allowsAnyFile {
            for path in paths {
                if let taken = DropItems.acceptedFile(URL(fileURLWithPath: path), rule: release.rule),
                   let minted = presenter?.session?.mintHanded(taken, "drop") { docs.append(minted) }
            }
        }
        let outText = (live && release.rule.allowsText) ? text : ""
        let outUrl = (live && release.rule.allowsUrl) ? url : ""
        let decoded: [DragAccept.DecodedCustomItem] = (live && release.rule.acceptsCustom)
            ? customEntries.enumerated().compactMap { idx, entry in
                let physical = customBase + idx
                guard physical < DragAccept.maxDropCustomItems, DragAccept.isValidCustomType(entry.type),
                      let winner = release.rule.winningCustomType(from: [entry.type]) else { return nil }
                guard DragAccept.isValidCustomData(entry.data) else {
                    presenter?.session?.log("drop: custom item \(physical) (\(winner)) exceeds 64 KiB")
                    return nil
                }
                return DragAccept.DecodedCustomItem(index: physical, customType: winner, data: entry.data)
            }
            : []
        if live, release.rule.acceptsCustom, offerItems.count > DragAccept.maxDropCustomItems {
            presenter?.session?.log("drop: skipped \(offerItems.count - DragAccept.maxDropCustomItems) custom items past the \(DragAccept.maxDropCustomItems)-item limit")
        }
        let (admittedItems, skippedBudget) = DragAccept.filterAndBudgetCustomItems(decoded, reject: release.reject)
        if skippedBudget > 0 { presenter?.session?.log("drop: skipped \(skippedBudget) custom items past the 1 MiB limit") }
        var taken: Bool?
        let settled: (Bool) -> Void = { [weak self] delivered in
            taken = delivered
            self?.leave(release.others)
            if !delivered, let takerLeave = release.takerLeave { self?.leave([takerLeave]) }
        }
        if live { deliver(docs, outText, outUrl, types: release.types, items: admittedItems, to: release.target, line: release.line, settled: settled) }
        else { settled(false) }
        // A drop waiting for the batch being applied is taken as the presenter's other waiting events are
        let delivered = live && taken != false
        if !delivered {
            if !live { return ["error": "drop: refused: view \(release.target.id) no longer takes a drop once its `dragenter` ran", "refused": true] }
            return ["error": "drop: refused: no accepted items survived filtering", "refused": true]
        }
        return ["tapped": Int(release.target.id), "drop": paths.count, "delivery": "presenter"]
    }

    // MARK: Resolution and tracking

    private struct Resolved {
        let verdict: DragAccept.Verdict
        let target: NodeView?
        let winner: NodeView?
        let chain: [NodeView]
        let fieldOwner: NodeView?
        let fieldKeepsNative: Bool
    }

    /// The drop owner at window point `point`, its verdict, whether a field there keeps
    /// the drag, and the hover chain as `dropAccept` filters it (LLP 1094.002 D2, D3)
    private func resolve(at point: CGPoint, offer: Offer) -> Resolved {
        let found = nodes(at: point)
        let fieldKeepsNative: Bool
        if let fieldOwner = found.fieldOwner, fieldOwner !== found.target {
            if let target = found.target {
                let (rule, reject, _) = DragAccept.rule(of: target.props)
                if case .tokens = rule, offer.matchesFilesOrCustom(rule: rule, reject: reject) {
                    fieldKeepsNative = false
                } else {
                    fieldKeepsNative = offer.textual
                }
            } else {
                fieldKeepsNative = offer.textual
            }
        } else {
            fieldKeepsNative = false
        }

        let verdict: DragAccept.Verdict
        if let target = found.target, !fieldKeepsNative, let presenter {
            let (rule, reject, _) = DragAccept.rule(of: target.props)
            let accepts = offer.accepts(rule: rule, reject: reject)
            let selfHover = offer.own?.containsSource(
                presenterId: ObjectIdentifier(presenter),
                nodeId: target.id,
                incarnation: target.incarnation
            ) == true
            verdict = DragAccept.computeVerdict(
                hasDrop: true,
                sourceAllowsCopy: offer.sourceAllowsCopy,
                fieldKeepsNative: false,
                isOwnSourceSelfHover: selfHover,
                accepts: accepts
            )
        } else {
            verdict = .cancel
        }

        let winner: NodeView? = (verdict == .copy) ? found.target : nil
        // A node that declares `dropAccept` joins the hover chain only as the drop owner with a copy
        // verdict; one without joins it as LLP 1094.000 D18 has it (LLP 1094.002 D3)
        let filteredChain = found.chain.filter { node in
            node.props["dropAccept"] == nil || node === winner
        }
        return Resolved(
            verdict: verdict,
            target: found.target,
            winner: winner,
            chain: filteredChain,
            fieldOwner: found.fieldOwner,
            fieldKeepsNative: fieldKeepsNative
        )
    }

    private func nodes(at point: CGPoint) -> (chain: [NodeView], target: NodeView?, fieldOwner: NodeView?) {
        guard let presenter, let hit = presenter.viewport.window?.hitTest(point, with: nil) else { return ([], nil, nil) }
        var chain: [NodeView] = [], target: NodeView?, fieldOwner: NodeView?
        for node in authoredForDrag(from: hit) where node.presenter === presenter {
            if target == nil, fieldOwner == nil, Self.editable(node).map({ hit.isDescendant(of: $0) }) == true { fieldOwner = node }
            guard !node.inert, !node.disabled else { continue }
            if node.handlers.contains("dragenter") || node.handlers.contains("dragover") || node.handlers.contains("dragleave") { chain.append(node) }
            if target == nil, node.handlers.contains("drop") { target = node }
        }
        return (chain, target, fieldOwner)
    }

    private static func editable(_ node: NodeView) -> UIView? {
        guard !node.disabled, !node.inert, node.props["editable"] != "false" else { return nil }
        if let area = node.textArea, area.isEditable { return area }
        if let field = node.field, field.isEnabled { return field }
        return nil
    }

    private func update(_ next: [NodeView], at point: CGPoint) { update(records: Self.records(next, at: point), at: point) }

    @discardableResult
    private func update(records next: [(Node, String)], at point: CGPoint, leaving taken: [Node: LeaveRecord] = [:], deferLeaves: Bool = false) -> [LeaveRecord] {
        let before = entered, now = next.map(\.0)
        let currentTypesJSON = offer.typesJSON
        entered = now
        last = point
        for node in before where !now.contains(node) { heard[node] = nil }
        for node in now where !before.contains(node) { heard[node] = nil }
        let enters = next.filter { node, _ in view(node)?.handlers.contains("dragenter") == true && !before.contains(node) }
        let leaves: [LeaveRecord] = before.filter { !now.contains($0) }.compactMap { node in
            let types = visitTypes.removeValue(forKey: node) ?? currentTypesJSON
            let enter = sentEnters.removeValue(forKey: node)
            guard held.remove(node) == nil, let v = view(node), v.handlers.contains("dragleave") else { return nil }
            var record = taken[node] ?? LeaveRecord(node: node, line: Self.line(v, point), typesJSON: types)
            record.enter = enter
            return record
        }
        for (node, line) in enters {
            visitTypes[node] = currentTypesJSON
            if waiting[node] != nil { held.insert(node) }
            else if !hearEnter(node, line + "\n" + currentTypesJSON) {
                entered.removeAll { $0 == node }
                visitTypes[node] = nil
                sentEnters[node] = nil
            }
        }
        for node in entered where !before.contains(node) {
            if visitTypes[node] == nil { visitTypes[node] = currentTypesJSON }
            if waiting[node] != nil, view(node).map({ !$0.handlers.contains("dragenter") && $0.handlers.contains("dragover") }) == true {
                held.insert(node)
            }
        }
        if deferLeaves { return leaves }
        leave(leaves)
        return []
    }

    private func finish(records: [Node: LeaveRecord] = [:]) {
        turn &+= 1
        lookEnded()
        if !entered.isEmpty { update(records: [], at: last, leaving: records) }
        visitTypes = [:]
        sentEnters = [:]
        session = nil
        reporter = nil
        followedSession = nil
        exiting = false
        agentPayload = nil
        unfollowOwn()
    }

    private struct Release {
        let target: Node
        let line: String
        let rule: DragAccept.DropAcceptRule
        let reject: [String]
        let types: [String]
        let takerLeave: LeaveRecord?
        let others: [LeaveRecord]
    }

    private func release(at point: CGPoint, offer: Offer, expected: Node?, first: () -> Void = {}) -> Release? {
        lookEnded()
        exiting = true
        let resolved = resolve(at: point, offer: offer)
        let chain = Self.records(resolved.chain, at: point)
        let winnerMatch: NodeView?
        if let expected {
            winnerMatch = resolved.winner.flatMap { Node($0) == expected ? $0 : nil }
        } else {
            winnerMatch = resolved.winner
        }
        let targetSnap = winnerMatch.map { view -> (Node, String, DragAccept.DropAcceptRule, [String]) in
            let parsed = DragAccept.rule(of: view.props)
            return (Node(view), Self.line(view, point), parsed.rule, parsed.reject)
        }
        let chainLines = Dictionary(chain, uniquingKeysWith: { first, _ in first })
        first()
        if expected != nil, targetSnap == nil {
            // Enter no other node when the `.ancestor` proposal's node does not win the release: the
            // leaves owed are sent, and the drop is not delivered
            finish()
            return nil
        }
        // A synchronous drop runs before the leave of a sibling the release crossed (LLP 1094.002 D3).
        let crossingLeaves = update(records: chain, at: point, deferLeaves: targetSnap != nil)
        heardHeld(at: point, records: chainLines)
        guard let (targetNode, targetLine, rule, reject) = targetSnap else {
            let leaveRecords = Dictionary(chain.map { node, line in
                (node, LeaveRecord(node: node, line: line, typesJSON: visitTypes[node] ?? offer.typesJSON))
            }, uniquingKeysWith: { first, _ in first })
            finish(records: leaveRecords)
            return nil
        }
        var others = crossingLeaves.filter { $0.node != targetNode }
        var takerLeave: LeaveRecord?
        for node in entered {
            guard let v = view(node), v.handlers.contains("dragleave") else { continue }
            let rec = LeaveRecord(node: node, line: chainLines[node] ?? Self.line(v, point), typesJSON: visitTypes[node] ?? offer.typesJSON, enter: sentEnters[node])
            if node == targetNode { takerLeave = rec }
            else { others.append(rec) }
        }
        turn &+= 1
        entered = []
        visitTypes = [:]
        sentEnters = [:]
        session = nil
        reporter = nil
        followedSession = nil
        exiting = false
        agentPayload = nil
        unfollowOwn()
        return Release(
            target: targetNode,
            line: targetLine,
            rule: rule,
            reject: reject,
            types: offer.types,
            takerLeave: takerLeave,
            others: others
        )
    }

    private func owe() {
        guard lookLink == nil, session != nil, !exiting, hovers || drops?.hovers == true else { return }
        let target = OneShotLinkTarget { [weak self] in self?.look() }
        let link = CADisplayLink(target: target, selector: #selector(OneShotLinkTarget.tick(_:)))
        link.add(to: .main, forMode: .common)
        (lookLink, lookTarget) = (link, target)
    }

    func frameForTesting() -> Bool {
        guard let link = lookLink, let lookTarget else { return false }
        lookTarget.tick(link)
        return true
    }

    func look() {
        lookLink?.invalidate()
        lookLink = nil
        guard session != nil, !exiting else { return }
        if let drops, let followed = followedSession, let under = drops.tracker(at: last), under !== self, under.canFollow(followed) {
            return drops.lookHandOff(followed, from: self, to: under, at: last)
        }
        hover(at: last)
    }

    private func hover(at point: CGPoint, departed: () -> Void = {}) {
        let resolved = resolve(at: point, offer: offer)
        let crossings = Self.records(resolved.chain, at: point)
        let winnerNode = resolved.winner.map(Node.init)
        let typesJSON = offer.typesJSON
        let records = resolved.chain.filter { $0.handlers.contains("dragover") }.map { node -> (Node, String) in
            let n = Node(node)
            let payload = Self.line(node, point) + "\n" + (winnerNode == n ? "copy" : "none") + "\n" + typesJSON
            return (n, payload)
        }
        update(records: crossings, at: point)
        // Give the nodes still in the chain the offer's `types`, which `willAdd` may have changed
        for node in entered { visitTypes[node] = typesJSON }
        departed()
        let hears = { [weak self] (node: Node, view: NodeView) in
            guard let self else { return false }
            return !exiting && entered.contains(node) && !held.contains(node) && !view.inert && !view.disabled && view.handlers.contains("dragover")
        }
        for (node, payload) in records where heard[node] != payload {
            if hear(node, 71, payload, still: { hears(node, $0) }) { heard[node] = payload }
        }
    }

    private func lookEnded() {
        lookLink?.invalidate()
        lookLink = nil
        heard = [:]
    }

    func waits(_ nodes: [Node]) {
        for node in nodes { waiting[node, default: 0] += 1 }
    }

    func lands(_ landed: [Node]) {
        for node in landed {
            guard let count = waiting[node] else { continue }
            waiting[node] = count > 1 ? count - 1 : nil
        }
        guard session != nil, !exiting else { return }
        let resolved = resolve(at: last, offer: offer)
        let chain = Self.records(resolved.chain, at: last)
        update(records: chain, at: last)
        heardLanded(at: last, records: Dictionary(chain, uniquingKeysWith: { first, _ in first }))
    }

    private func heardLanded(at point: CGPoint, records: [Node: String]) {
        for node in entered where waiting[node] == nil && held.remove(node) != nil { release(node, at: point, record: records[node]) }
    }

    private func heardHeld(at point: CGPoint, records: [Node: String] = [:]) {
        for node in entered where held.remove(node) != nil { release(node, at: point, record: records[node]) }
    }

    private func release(_ node: Node, at point: CGPoint, record: String? = nil) {
        guard let view = view(node), !view.inert, !view.disabled,
              view.handlers.contains("dragenter") || view.handlers.contains("dragover") else {
            visitTypes[node] = nil
            return entered.removeAll { $0 == node }
        }
        let typesJSON = visitTypes[node] ?? offer.typesJSON
        visitTypes[node] = typesJSON
        if view.handlers.contains("dragenter") { hearEnter(node, (record ?? Self.line(view, point)) + "\n" + typesJSON) }
        if session != nil { owe() }
    }

    private func leave(_ records: [LeaveRecord]) {
        for record in records {
            hear(record.node, 56, record.line + "\n" + record.typesJSON, leaveAfter: record.enter) { $0.handlers.contains("dragleave") }
        }
    }

    private func deliver(
        _ files: [String],
        _ text: String,
        _ url: String,
        types: [String],
        items: [DragAccept.DecodedCustomItem],
        to node: Node,
        line: String,
        settled: @escaping (Bool) -> Void
    ) {
        guard !files.isEmpty || !text.isEmpty || !url.isEmpty || !items.isEmpty, takes(node), view(node) != nil, let presenter,
              let json = DragAccept.dropJSON(files: files, text: text, url: url, types: types, items: items) else { return settled(false) }
        own?.starting()
        presenter.drop(node.id, payload: { line + "\n" + json }, settled: settled)
    }

    @discardableResult
    private func hearEnter(_ node: Node, _ line: String) -> Bool {
        let enter = DragEnterDelivery()
        sentEnters[node] = enter
        return hear(node, 55, line, enter: enter) { !$0.inert && !$0.disabled && $0.handlers.contains("dragenter") }
    }

    @discardableResult
    private func hear(
        _ node: Node, _ kind: UInt32, _ line: String, enter: DragEnterDelivery? = nil,
        leaveAfter: DragEnterDelivery? = nil, still: @escaping (NodeView) -> Bool
    ) -> Bool {
        guard view(node).map(still) == true else { return false }
        own?.starting()
        guard let view = view(node) else { return false }
        return presenter?.dragHoverEvent(view, kind, line, enter: enter, leaveAfter: leaveAfter, still: still) == true
    }

    private func takes(_ node: Node) -> Bool {
        guard let view = view(node) else { return false }
        return view.handlers.contains("drop") && !view.inert && !view.disabled
    }

    private func view(_ node: Node) -> NodeView? { presenter?.views[node.id].flatMap { Node($0) == node ? $0 : nil } }

    private static func records(_ nodes: [NodeView], at point: CGPoint) -> [(Node, String)] {
        nodes.map { (Node($0), line($0, point)) }
    }

    static func line(_ node: NodeView, _ point: CGPoint) -> String {
        let at = node.convert(point, from: nil), box = node.contentBox(), client = node.presenter?.client(point) ?? point
        return "\(Double(at.x - box.minX)),\(Double(at.y - box.minY)),\(Double(client.x)),\(Double(client.y))"
    }
}

private final class OneShotLinkTarget: NSObject {
    let fire: () -> Void
    init(_ fire: @escaping () -> Void) { self.fire = fire }
    @objc func tick(_ link: CADisplayLink) {
        link.invalidate()
        fire()
    }
}
#endif
