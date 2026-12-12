// `pointerdown` and `pointerup` on UIKit (LLP 1005 §3; Charlie,
// 2026-10-03): DOM's names for a touch going down on a node and coming up
// or being cancelled, bubbling to every enabled ancestor that hears either
// (Charlie, 2026-10-15), and `pointermove` while it is down (LLP 1056 §3 stage
// 3: UIKit delivers moves once a frame; a touch has no hover, and an iPad's
// pointer hovering is not delivered). An observer, not a gesture: it never
// recognizes, so it takes nothing from a press, a pan, a long press or the
// scroll view, and it fires before any of them has decided.
#if os(iOS) || os(tvOS)
import UIKit

extension UITouch {
    #if os(iOS)
    var exactPointerType: String { type == .pencil ? "pen" : type == .indirectPointer ? "mouse" : "touch" }
    #else
    var exactPointerType: String { "touch" }
    #endif
    package var pressInput: PressInput { PressInput(detail: tapCount, pointerType: exactPointerType) }
    /// Mouse is always primary; a touch or pen is primary when no other of its type is down
    /// in the window (for simultaneous touches, the first by identity), read from `UIEvent.allTouches`.
    func isPrimary(in event: UIEvent?) -> Bool {
        let type = exactPointerType
        guard type != "mouse" else { return true }
        return !(event?.allTouches ?? []).contains { other in
            guard other !== self, other.window === window, other.exactPointerType == type else { return false }
            return other.phase == .moved || other.phase == .stationary
                || (other.phase == .began && phase == .began && ObjectIdentifier(other) < ObjectIdentifier(self))
        }
    }
}

extension Presenter {
    /// `at`: touch point in window; `input`: touch or agent press input, nil for eventless presses.
    package func press(_ id: UInt32, held: String = "", at: CGPoint? = nil, input: PressInput? = nil, bubbled: Bool = false) {
        if at != nil { focusByKeyboard = false }
        fieldSelections.flush(); navigation.finishBootOwner()
        let finishActivation = views[id].flatMap(navigation.beginSearchActivation)
        defer { finishActivation?() }
        let saved = (pressHeld, pressPoint, pressInput)
        pressHeld = held; pressPoint = at.map(client); pressInput = input
        defer { (pressHeld, pressPoint, pressInput) = saved }
        let original = views[id]
        // A link takes its press, followed or not: no `press` above it hears
        if let original, let url = original.defaultLink {
            if original.activateLink(url, bubbled: bubbled) { return }
        } else { dispatchPressHandler(id, from: original, at: at, bubbled: bubbled) }
        if let original, views[id] === original { menus.invoke(original, bubbled: bubbled) }
    }
    /// Touches whose `pointerdown` retired or rebound the hit node or closed an
    /// opening they cross before the hit view's down: UIKit's touches are never
    /// shared between sessions.
    package var cancelledPressTouches: NSHashTable<UITouch> { Self.cancelledPressTouches }
    private static let cancelledPressTouches = NSHashTable<UITouch>.weakObjects()
    /// Touch-down node identity (`id`, `incarnation`), recorded independent of
    /// pointer handlers so a scroll view's delayed content touch cannot arm or
    /// press a pooled replacement row when the hit row changes before delivery.
    private static let touchDownHits = NSMapTable<UITouch, TouchDownHit>.weakToStrongObjects()
    @MainActor package static func noteTouchDown(_ touch: UITouch) {
        guard touchDownHits.object(forKey: touch) == nil, let raw = touch.view else { return }
        #if os(iOS)
        let source = (raw as? any SharedSelectionSurface).flatMap { $0.paragraph(under: touch) } ?? raw
        #else
        let source = raw
        #endif
        guard let hit = NodeView.innermost(source), hit.incarnation != 0 else { return }
        touchDownHits.setObject(TouchDownHit(hit), forKey: touch)
    }
    package static func touchHitStale(_ touch: UITouch) -> Bool {
        touchDownHits.object(forKey: touch)?.isStale == true
    }
    /// A window point from the viewport's top-left, the page scroll applied:
    /// DOM's `clientX`/`clientY`, `frame()`'s space (LLP 1094 D11). tvOS's
    /// samples (the agent's pan, a long press) read it too.
    package func client(_ windowPoint: CGPoint) -> CGPoint {
        let p = viewport.convert(windowPoint, from: nil)
        return CGPoint(x: p.x - viewport.pageOrigin.x, y: p.y - viewport.pageOrigin.y)
    }
    /// A viewport point, `client`'s answer, in `view`'s coordinates.
    func point(fromClient p: CGPoint, in view: UIView) -> CGPoint {
        view.convert(CGPoint(x: p.x + viewport.pageOrigin.x, y: p.y + viewport.pageOrigin.y), from: viewport)
    }
    /// The viewport's size, what an inset's percentage is of.
    var clientSize: CGSize { viewport.pageSize }
    func crossesPresentation(from view: UIView, to parent: UIView?) -> Bool {
        parent != nil && parent !== view.superview
    }
}
#endif

#if os(iOS)
import UIKit

extension UIView {
    /// Whether this view or any superview is hidden (e.g. `display: none`).
    var isHiddenOrHiddenAncestor: Bool {
        sequence(first: self, next: \.superview).contains(where: \.isHidden)
    }
}

private final class WeakPointerRecognizer {
    weak var value: PointerRecognizer?
    init(_ value: PointerRecognizer) { self.value = value }
}

/// Per-presenter coordination across active `PointerRecognizer` contacts so an
/// ancestor recognizer can adopt a touch when a nearer pointer holder leaves the
/// hierarchy or hides (`display: none`), without cancelling the ancestor's drag.
private final class PointerHub {
    private static let hubs = NSMapTable<UIView, PointerHub>.weakToStrongObjects()
    static func of(_ presenter: Presenter) -> PointerHub {
        if let existing = hubs.object(forKey: presenter.viewport) { return existing }
        let hub = PointerHub()
        hubs.setObject(hub, forKey: presenter.viewport)
        return hub
    }
    static func existing(_ presenter: Presenter) -> PointerHub? {
        hubs.object(forKey: presenter.viewport)
    }
    var active: [ObjectIdentifier: PointerRecognizer.Contact] = [:]
    var standby: [ObjectIdentifier: [WeakPointerRecognizer]] = [:]
    func addStandby(_ recognizer: PointerRecognizer, for key: ObjectIdentifier) {
        var list = (standby[key] ?? []).filter { $0.value != nil }
        if !list.contains(where: { $0.value === recognizer }) { list.append(WeakPointerRecognizer(recognizer)) }
        standby[key] = list
    }
    func removeStandby(_ recognizer: PointerRecognizer, for key: ObjectIdentifier) {
        guard var list = standby[key] else { return }
        list.removeAll { $0.value == nil || $0.value === recognizer }
        standby[key] = list.isEmpty ? nil : list
    }
}

final class PointerRecognizer: UIGestureRecognizer {
    weak var node: NodeView?
    /// A sheet mount's observer for the presented route's logical
    /// ancestors: each touch resolves its own listener node.
    weak var relay: MountRelay?
    /// The shared selection surface this recognizer is on.
    weak var selection: (any SharedSelectionSurface)?
    /// One active touch/pen/pointer contact held by this recognizer (LLP 1005 §Events, #3002).
    fileprivate final class Contact {
        let touch: UITouch
        @NodeRef var node: NodeView? = nil
        weak var presenter: Presenter?
        weak var owner: PointerRecognizer?
        weak var source: UIView?
        weak var pressArea: TextArea?
        weak var pressField: TextField?
        let pressHold: TouchPressHold?
        let id: Int
        let isPrimary: Bool
        let relayed: Bool
        var buttons: Int
        var inBegan = false
        let path: [NodeRef]
        var observers: [WeakPointerRecognizer] = []
        init(touch: UITouch, node: NodeView, presenter: Presenter?, owner: PointerRecognizer, source: UIView?, relayed: Bool, pressArea: TextArea?, pressField: TextField?, pressHold: TouchPressHold?, id: Int, isPrimary: Bool, buttons: Int, path: [NodeRef]) {
            self.touch = touch; self.node = node; self.presenter = presenter; self.owner = owner
            self.source = source; self.relayed = relayed
            self.pressArea = pressArea; self.pressField = pressField; self.pressHold = pressHold
            self.id = id; self.isPrimary = isPrimary; self.buttons = buttons; self.path = path
        }
        func addObserver(_ recognizer: PointerRecognizer) {
            observers.removeAll { $0.value == nil }
            if !observers.contains(where: { $0.value === recognizer }) {
                observers.append(WeakPointerRecognizer(recognizer))
            }
        }
        func survivingObserver(excluding leaving: PointerRecognizer, leavingSubtree: UIView?) -> PointerRecognizer? {
            observers.removeAll { $0.value == nil }
            return observers.compactMap(\.value).first { candidate in
                guard candidate !== leaving, let v = candidate.view, v.window != nil, !v.isHiddenOrHiddenAncestor else { return false }
                if let leavingSubtree, v.isDescendant(of: leavingSubtree) { return false }
                return true
            }
        }
        func releaseEarlyPresses(cancellingHolds: Bool = false) {
            pressArea?.earlyPressEnded(touch)
            pressField?.earlyPressEnded(touch)
            if cancellingHolds { pressHold?.cancel() }
            else { pressHold?.earlyEnded(touch) }
        }
    }
    fileprivate var contacts: [ObjectIdentifier: Contact] = [:]
    /// Touches owned by a nearer descendant recognizer that this ancestor stays
    /// attached to so it can adopt them if the nearer holder leaves or hides.
    private var observed: Set<ObjectIdentifier> = []
    private var hubPresenter: Presenter? { node?.presenter ?? relay?.presenter ?? selection?.owner?.presenter }
    /// No touch held or observed: a pooled row may keep it (it is synced with the
    /// handlers it is reused with).
    var idle: Bool { contacts.isEmpty && observed.isEmpty }

    /// DOM's `buttons` for UIKit's mask: primary 1, secondary 2, middle 4,
    /// back 8, forward 16 (UIKit numbers them from 1: middle is its third).
    static func domButtons(_ mask: UIEvent.ButtonMask) -> Int {
        var b = 0
        if mask.contains(.primary) { b |= 1 }
        if mask.contains(.secondary) { b |= 2 }
        if mask.contains(.button(3)) { b |= 4 }
        if mask.contains(.button(4)) { b |= 8 }
        if mask.contains(.button(5)) { b |= 16 }
        return b == 0 ? 1 : b
    }
    /// DOM's `button` for the lowest of `buttons`' bits: the press's.
    static func domButton(_ buttons: Int) -> Int {
        switch buttons & -buttons {
        case 2: return 2
        case 4: return 1
        case 8: return 3
        case 16: return 4
        default: return 0
        }
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesBegan(touches, with: event)
        node?.presenter?.focusByKeyboard = false
        relay?.presenter?.focusByKeyboard = false
        // Held touches that ended unseen go first.
        releaseEnded()
        let initialHits: [ObjectIdentifier: HeldNode] = touches.count > 1 ? Dictionary(uniqueKeysWithValues: touches.compactMap { t in
            guard let hitNode = Self.source(t).flatMap(NodeView.innermost),
                  hitNode.presenter?.views[hitNode.id] === hitNode, hitNode.incarnation != 0 else { return nil }
            return (ObjectIdentifier(t), HeldNode(hitNode))
        }) : [:]
        for t in touches {
            Presenter.noteTouchDown(t)
            let key = ObjectIdentifier(t)
            if contacts[key] != nil { continue }
            let source = Self.source(t)
            // A pointer callback can retire a hit before the view receives this touch.
            let layoutHit = source.flatMap { LayoutHits.touched($0, at: t.location(in: nil)) }
            let resolved: NodeView?
            if let selection {
                resolved = selection.paragraph(under: t).flatMap { paragraph in
                    guard let owner = selection.owner else { return nil }
                    // The owner and its ancestors already observe the physical surface.
                    return sequence(first: paragraph as UIView, next: { paragraph.presenter?.pointerParent(of: $0) ?? $0.superview })
                        .compactMap { $0 as? NodeView }
                        .first { $0 !== owner && $0.isDescendant(of: owner) && $0.wantsPointer && !$0.disabled }
                }
            } else if let relay {
                resolved = relay.listener(source) { $0.wantsPointer }
            } else {
                resolved = node
            }
            // A contact going down ends a live press's handoff before its `pointerdown` runs.
            resolved?.presenter?.supersedePress()
            let targetAllowed = resolved.map {
                !$0.disabled && !(relay != nil ? $0.authoredInert : $0.inert) && !$0.isHiddenOrHiddenAncestor
            } ?? false
            let hub = resolved?.presenter.map(PointerHub.of)
            if let existing = hub?.active[key] {
                if existing.owner === self { continue }
                if targetAllowed {
                    if existing.owner == nil, let v = view, v.window != nil, !v.isHiddenOrHiddenAncestor {
                        existing.owner = self
                        contacts[key] = existing
                        observed.remove(key)
                    } else {
                        existing.addObserver(self)
                        observed.insert(key)
                    }
                    continue
                }
                ignore(t, for: event)
                continue
            }
            if targetAllowed, let targetNode = resolved, relay == nil, nearer(source, to: targetNode) {
                if let hit = initialHits[key], let presenter = targetNode.presenter ?? hit.node?.presenter,
                   hit.live(in: presenter) == nil {
                    presenter.cancelledPressTouches.add(t)
                }
                observed.insert(key)
                hub?.addStandby(self, for: key)
                continue
            }
            guard targetAllowed, let targetNode = resolved else {
                if let hit = initialHits[key], let presenter = resolved?.presenter ?? hit.node?.presenter,
                   hit.live(in: presenter) == nil {
                    presenter.cancelledPressTouches.add(t)
                }
                ignore(t, for: event)
                continue
            }
            let presenter = targetNode.presenter
            let touchId = presenter?.issueTouchId() ?? 2
            let buttons = t.type == .indirectPointer ? Self.domButtons(event.buttonMask) : 1
            // This recognizer's node is the innermost that hears the pointer:
            // the others from here up stay on standby (`observed`) and let it
            // send the bubbling down and up for them all.
            let path = Self.bubbling(from: targetNode, relayed: relay != nil).map { NodeRef(wrappedValue: $0) }
            let start = source.flatMap(NodeView.innermost)
            let area: TextArea? = source.flatMap { view in
                guard let area = start?.textArea as? TextArea, view.isDescendant(of: area) else { return nil }
                return area
            }
            let field: TextField? = area == nil ? source.flatMap { view in
                guard let field = start?.field as? TextField, view.isDescendant(of: field) else { return nil }
                return field
            } : nil
            let hold: TouchPressHold? = (area == nil && field == nil)
                ? TouchPressHold(fields: presenter?.fieldSelections, scope: source ?? targetNode) : nil
            let contact = Contact(touch: t, node: targetNode, presenter: presenter, owner: self, source: source, relayed: relay != nil, pressArea: area, pressField: field, pressHold: hold, id: touchId, isPrimary: t.isPrimary(in: event), buttons: buttons, path: path)
            contact.inBegan = true
            if let waiting = hub?.standby.removeValue(forKey: key) {
                for entry in waiting {
                    if let observer = entry.value, observer !== self { contact.addObserver(observer) }
                }
            }
            contacts[key] = contact
            hub?.active[key] = contact
            area?.earlyPressBegan(t)
            field?.earlyPressBegan(t)
            hold?.earlyBegan(t, fields: presenter?.fieldSelections, scope: source ?? targetNode)
            let hit = initialHits[key] ?? start.flatMap { hitNode -> HeldNode? in
                guard let presenter, presenter.views[hitNode.id] === hitNode, hitNode.incarnation != 0 else { return nil }
                return HeldNode(hitNode)
            }
            let target = start.flatMap { start -> NodeView? in
                let point = t.location(in: nil), local = start.local(point)
                if presenter?.svg?.target(start.id, at: local) != nil
                    || start.inlineActivationTarget(at: local) != nil || start.inlineLink(at: local) != nil { return nil }
                return start.activationTarget(at: point)
            }
            let pressPath = source.flatMap { start -> PressPath? in
                guard let presenter, let target else { return nil }
                let path = PressPath(from: start, to: target, presenter: presenter)
                return path.bubbled ? path : nil
            }
            let lifetimes = pressPath == nil && target != nil ? source.map { presenter?.pressLifetimes(from: $0, to: target) ?? [] } ?? [] : []
            // A handler may disable a node further up before its turn, or stop
            // this down; the up's path and the hold stay.
            presenter?.defaultPrevented = false
            Self.dispatch(path.filter { $0.wrappedValue?.handlers.contains("pointerdown") == true }, in: presenter) { n in
                if !n.disabled, !n.isHiddenOrHiddenAncestor {
                    n.presenter?.pointer(n.id, .down, Self.sample(t, contact: contact, button: Self.domButton(contact.buttons), modifiers: modifierFlags, at: n))
                }
            }
            contact.inBegan = false
            if contacts[key] === contact,
               view?.window == nil || view?.isHiddenOrHiddenAncestor == true || (node.map { !Self.live($0) } == true) {
                handOffContact(for: key, leavingSubtree: nil)
            }
            if layoutHit?.isLive == false { presenter?.cancelledPressTouches.add(t) }
            if let hit, let presenter, hit.live(in: presenter) == nil {
                contact.source = nil
                presenter.cancelledPressTouches.add(t)
            }
            // Prevented, the view it went down on takes no focus from this touch (LLP 1005 §3).
            if presenter?.defaultPrevented == true { presenter?.preventedTouches.add(t) }
            presenter?.defaultPrevented = false
            if let pressPath, let presenter {
                if !pressPath.isLive(in: presenter) { presenter.cancelledPressTouches.add(t) }
            } else if !lifetimes.allSatisfy({ $0() }) { presenter?.cancelledPressTouches.add(t) }
        }
    }
    private static func source(_ touch: UITouch) -> UIView? {
        let view = touch.view
        return (view as? any SharedSelectionSurface)?.paragraph(under: touch) ?? view
    }
    /// One bubbling dispatch to `nodes`, innermost first, each still the
    /// tree's when its turn comes, until a handler calls `stopPropagation()`.
    private static func dispatch(_ nodes: [NodeRef], in presenter: Presenter?, _ send: (NodeView) -> Void) {
        guard let presenter else { return }
        presenter.propagating {
            for ref in nodes {
                guard let n = ref.wrappedValue, Self.live(n) else { continue }
                send(n)
                if presenter.propagationStopped { break }
            }
        }
    }
    /// Up the authored tree (`Presenter.authoredNodes`). Modal inertness
    /// blocks direct hits on the page behind a sheet, not logical bubbling
    /// relayed out of the sheet (LLP 1123 D2).
    static func bubbling(from node: NodeView) -> [NodeView] { bubbling(from: node, relayed: false) }
    static func bubbling(from node: NodeView, relayed: Bool) -> [NodeView] {
        (node.presenter?.authoredNodes(from: node) ?? [node]).filter {
            !$0.disabled && !(relayed || $0 !== node ? $0.authoredInert : $0.inert)
                && ($0.handlers.contains("pointerdown") || $0.handlers.contains("pointerup") || $0.handlers.contains("pointercancel"))
        }
    }
    /// Still the tree's node: a handler further in may have removed it.
    private static func live(_ node: NodeView) -> Bool { node.presenter?.views[node.id] === node }
    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesMoved(touches, with: event)
        for t in touches {
            Presenter.noteTouchDown(t)
            let key = ObjectIdentifier(t)
            if let contact = contacts[key] {
                guard let node = contact.node, Self.live(node), !node.isHiddenOrHiddenAncestor,
                      !(contact.relayed ? node.authoredInert : node.inert),
                      node.handlers.contains("pointermove") else { continue }
                if t.type == .indirectPointer { contact.buttons = Self.domButtons(event.buttonMask) }
                node.presenter?.pointer(node.id, .move, Self.sample(t, contact: contact, button: -1, modifiers: modifierFlags, at: node))
            } else if observed.contains(key), let presenter = hubPresenter, let hub = PointerHub.existing(presenter),
                      let contact = hub.active[key],
                      contact.owner == nil || contact.owner?.view?.window == nil || contact.owner?.view?.isHiddenOrHiddenAncestor == true {
                contact.owner?.contacts.removeValue(forKey: key)
                contact.owner = self
                contacts[key] = contact
                observed.remove(key)
            }
        }
    }
    /// The record of `t` as `node` sees it, from its content box: a pencil's or
    /// 3D Touch's force over its maximum where UIKit measures one, else DOM's 0.5 while down.
    fileprivate static func sample(_ t: UITouch, contact: Contact, lifted: Bool = false, button: Int, modifiers: UIKeyModifierFlags, at node: NodeView) -> PointerSample {
        let point = t.location(in: node), box = node.contentBox()
        let client = node.presenter?.client(t.location(in: nil)) ?? .zero
        let type = t.exactPointerType
        let pressure = lifted ? 0 : t.maximumPossibleForce > 0 ? Double(t.force / t.maximumPossibleForce) : 0.5
        // The keys a hardware keyboard holds, an iPad's ⇧ or ⌘ (gallery F20).
        return PointerSample(x: Double(point.x - box.minX), y: Double(point.y - box.minY), buttons: lifted ? 0 : contact.buttons,
                             pressure: pressure, type: type, id: type == "mouse" ? 1 : contact.id,
                             clientX: Double(client.x), clientY: Double(client.y), held: KeyCodes.held(modifiers),
                             button: button, isPrimary: contact.isPrimary)
    }
    /// Whether an enabled pointer node between the touched view and `target`
    /// takes the touch: the innermost does, as on the web and macOS.
    func nearer(_ touched: UIView?, to target: NodeView? = nil) -> Bool {
        let stop = target ?? node
        var view = touched
        while let v = view, v !== stop {
            if let n = v as? NodeView, n.wantsPointer, !n.disabled,
               !(relay != nil ? n.authoredInert : n.inert), !n.isHiddenOrHiddenAncestor { return true }
            // A `portal` mover's own relay takes it (`syncPortalRelay`).
            if stop?.presenter?.declaredParent(of: v) != nil { return true }
            // A node lifted over the tab container is nearer through its parent (LLP 1083.000 D4)
            view = stop?.presenter?.navigation.lifted?.parent(of: v) ?? v.superview
        }
        return false
    }
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesEnded(touches, with: event)
        lift(touches, with: event, kind: .up)
    }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesCancelled(touches, with: event)
        lift(touches, with: event, kind: .cancel)
    }
    private func lift(_ touches: Set<UITouch>, with event: UIEvent, kind: PointerKind) {
        let hub = hubPresenter.flatMap(PointerHub.existing)
        for t in touches {
            Presenter.noteTouchDown(t)
            let key = ObjectIdentifier(t)
            if let contact = contacts.removeValue(forKey: key) {
                let contactHub = contact.presenter.flatMap(PointerHub.existing) ?? hub
                if contactHub?.active[key] === contact { contactHub?.active.removeValue(forKey: key) }
                contactHub?.standby.removeValue(forKey: key)
                if contact.owner === self { contact.owner = nil }
                Self.finish(contact, kind: kind, modifiers: modifierFlags)
            } else if observed.remove(key) != nil {
                hub?.removeStandby(self, for: key)
                if let contact = hub?.active[key],
                   contact.owner == nil || contact.owner?.view?.window == nil || contact.owner?.view?.isHiddenOrHiddenAncestor == true {
                    contact.owner?.contacts.removeValue(forKey: key)
                    hub?.active.removeValue(forKey: key)
                    hub?.standby.removeValue(forKey: key)
                    contact.owner = nil
                    Self.finish(contact, kind: kind, modifiers: modifierFlags)
                }
            }
        }
        releaseEnded()
        // Transition to `.failed` only once all touches in the event have ended: failing while another
        // finger stays down blocks later touches on this recognizer, while leaving it `.possible` after
        // the sequence ends keeps UIKit from resetting a scroll view's pan.
        let allEnded = event.allTouches?.allSatisfy { $0.phase == .ended || $0.phase == .cancelled } ?? true
        if contacts.isEmpty && observed.isEmpty && allEnded { state = .failed }
    }
    /// Held touches that ended or cancelled unseen (a menu taking the tap that opened it).
    private func releaseEnded() {
        let ended = contacts.filter { $0.value.touch.phase == .ended || $0.value.touch.phase == .cancelled }
        for (key, contact) in ended {
            contacts.removeValue(forKey: key)
            let contactHub = contact.presenter.flatMap(PointerHub.existing)
            if contactHub?.active[key] === contact { contactHub?.active.removeValue(forKey: key) }
            contactHub?.standby.removeValue(forKey: key)
            if contact.owner === self { contact.owner = nil }
            Self.finish(contact, kind: contact.touch.phase == .cancelled ? .cancel : .up, modifiers: modifierFlags)
        }
        if !observed.isEmpty, let presenter = hubPresenter, let hub = PointerHub.existing(presenter) {
            for key in Array(observed) {
                if let contact = hub.active[key] {
                    if contact.touch.phase == .ended || contact.touch.phase == .cancelled { observed.remove(key) }
                } else if hub.standby[key] == nil {
                    observed.remove(key)
                }
            }
        }
    }
    func cancel(_ held: UITouch) {
        let key = ObjectIdentifier(held)
        if let contact = contacts.removeValue(forKey: key) {
            let contactHub = contact.presenter.flatMap(PointerHub.existing)
            if contactHub?.active[key] === contact { contactHub?.active.removeValue(forKey: key) }
            contactHub?.standby.removeValue(forKey: key)
            if contact.owner === self { contact.owner = nil }
            Self.finish(contact, kind: .cancel, modifiers: modifierFlags)
        } else if observed.remove(key) != nil {
            hubPresenter.flatMap(PointerHub.existing)?.removeStandby(self, for: key)
        }
    }
    /// Transfer active contacts to a surviving ancestor observer before this
    /// recognizer leaves the window, hides, or is retired; drop any with no
    /// surviving observer so a removed sole holder hears nothing more.
    func handOff(leavingSubtree: UIView? = nil) {
        for key in Array(contacts.keys) { handOffContact(for: key, leavingSubtree: leavingSubtree) }
        if !observed.isEmpty, let hub = hubPresenter.flatMap(PointerHub.existing) {
            for key in observed { hub.removeStandby(self, for: key) }
            observed.removeAll()
        }
    }
    private func handOffContact(for key: ObjectIdentifier, leavingSubtree: UIView?) {
        guard let contact = contacts.removeValue(forKey: key) else { return }
        if contact.owner === self { contact.owner = nil }
        let hub = contact.presenter.flatMap(PointerHub.existing)
        if let next = contact.survivingObserver(excluding: self, leavingSubtree: leavingSubtree) {
            next.observed.remove(key)
            next.contacts[key] = contact
            contact.owner = next
        } else if contact.inBegan, contact.path.contains(where: { $0.wrappedValue.map { Self.live($0) && !$0.isHiddenOrHiddenAncestor } == true }) {
            // Leave orphaned in `hub.active` so an outer recognizer whose `touchesBegan`
            // runs later in this same turn adopts it without re-firing `pointerdown`.
        } else {
            if hub?.active[key] === contact { hub?.active.removeValue(forKey: key) }
            hub?.standby.removeValue(forKey: key)
            contact.releaseEarlyPresses(cancellingHolds: true)
        }
    }
    fileprivate static func finish(_ contact: Contact, kind: PointerKind, modifiers: UIKeyModifierFlags) {
        let held = contact.touch
        let presenter = contact.presenter
        defer { contact.releaseEarlyPresses() }
        // A turn later, once UIKit's own tap (a field's focus or a scroll view's
        // delayed content touch flushed on lift) has had the lift.
        if presenter?.preventedTouches.contains(held) == true { DispatchQueue.main.async { [weak presenter] in presenter?.preventedTouches.remove(held) } }
        if presenter?.cancelledPressTouches.contains(held) == true { DispatchQueue.main.async { [weak presenter] in presenter?.cancelledPressTouches.remove(held) } }
        let name = kind == .up ? "pointerup" : "pointercancel"
        let nodes = contact.path.filter { ref in
            guard let n = ref.wrappedValue, n.handlers.contains(name), !n.isHiddenOrHiddenAncestor else { return false }
            if kind == .up {
                let relayed = contact.relayed || n !== contact.node
                if relayed ? n.authoredInert : n.inert { return false }
            }
            return true
        }
        Self.dispatch(nodes, in: presenter) { n in
            guard !n.isHiddenOrHiddenAncestor else { return }
            n.presenter?.pointer(n.id, kind, Self.sample(held, contact: contact, lifted: true, button: kind == .cancel ? -1 : Self.domButton(contact.buttons), modifiers: modifiers, at: n))
        }
        if Presenter.touchHitStale(held), let presenter, !presenter.cancelledPressTouches.contains(held) {
            presenter.cancelledPressTouches.add(held)
            DispatchQueue.main.async { [weak presenter] in presenter?.cancelledPressTouches.remove(held) }
        }
    }
    func releaseEarlyPresses(cancellingHolds: Bool = false) {
        for contact in contacts.values { contact.releaseEarlyPresses(cancellingHolds: cancellingHolds) }
    }
    deinit { releaseEarlyPresses() }
    override func reset() {
        super.reset()
        handOff()
        releaseEarlyPresses()
        contacts.removeAll()
        observed.removeAll()
    }
    // Never in anyone's way.
    override func canPrevent(_ preventedGestureRecognizer: UIGestureRecognizer) -> Bool { false }
    override func canBePrevented(by preventingGestureRecognizer: UIGestureRecognizer) -> Bool { false }
}

extension Presenter {
    /// What a touch's pointer events, long press and double tap bubble to
    /// from `view`, as DOM's bubble out of the top layer: a lifted popover's
    /// or a modal dialog's authored parent, though its view is in the top
    /// layer or a sheet, a grouped list's carried row's authored parent,
    /// though its view is in a cell, a presented route's logical parent,
    /// else the superview. `eventParent` stays inside a dialog's sheet: the
    /// walks on it also read inertness and visibility, which a modal dialog
    /// escapes.
    func pointerParent(of view: UIView) -> UIView? {
        if let parent = declaredParent(of: view) { return parent }
        if let node = view as? NodeView, let parent = dialogs.authoredParent(of: node) { return parent }
        return menus.logicalParent(of: view) ?? groupedLists?.logicalParent(of: view) ?? eventParent(of: view)
    }

    /// The nodes from `view` up the authored tree (`pointerParent`),
    /// innermost first, as a pointer event and a drag's events bubble.
    package func authoredNodes(from view: UIView) -> [NodeView] {
        var nodes: [NodeView] = []
        var next: UIView? = view
        while let at = next {
            if let node = at as? NodeView { nodes.append(node) }
            next = pointerParent(of: at) ?? at.superview
        }
        return nodes
    }
}

extension NodeView {
    /// Install or remove the node's pointer observer with its handlers.
    var wantsPointer: Bool { handlers.contains("pointerdown") || handlers.contains("pointerup") || handlers.contains("pointermove") || handlers.contains("pointercancel") }
    func syncPointerRecognizer() {
        let wants = wantsPointer
        if !wants, !hasPointerRecognizer { return }
        let current = gestureRecognizers?.first { $0 is PointerRecognizer }
        if wants, current == nil {
            let g = PointerRecognizer(target: nil, action: nil)
            g.node = self
            g.cancelsTouchesInView = false; g.delaysTouchesBegan = false; g.delaysTouchesEnded = false
            addGestureRecognizer(g)
            hasPointerRecognizer = true
        } else if !wants, let current {
            (current as? PointerRecognizer)?.handOff()
            (current as? PointerRecognizer)?.releaseEarlyPresses()
            removeGestureRecognizer(current)
            hasPointerRecognizer = false
        } else {
            hasPointerRecognizer = current != nil
        }
    }
    func handOffPointerContacts() {
        guard hasPointerRecognizer else { return }
        for g in gestureRecognizers ?? [] { (g as? PointerRecognizer)?.handOff() }
    }
    /// The node left the window or the map: its presses, and those another
    /// node's observer holds for a view inside it, no longer defer a blur.
    func releasePointerPresses() {
        if hasPointerRecognizer {
            for g in gestureRecognizers ?? [] {
                (g as? PointerRecognizer)?.releaseEarlyPresses(cancellingHolds: true)
            }
        }
        WindowPresses.shared.cancelHolds(under: self)
    }
}

extension Presenter {
    /// Whether `view` (or a descendant of it) is the touched source of an active
    /// pointer contact after `pointerdown`, so `NodePool` does not park/reuse it mid-drag
    /// while synchronous `pointerdown` row replacement can still pool-reuse safely.
    func isTouchedSource(_ view: UIView) -> Bool {
        guard let hub = PointerHub.existing(self), !hub.active.isEmpty else { return false }
        return hub.active.values.contains { !$0.inBegan && ($0.source === view || ($0.source?.isDescendant(of: view) == true)) }
    }
    /// Hand off any active contacts whose owning recognizer sits inside a view
    /// that just became hidden (`display: none`).
    func handOffHiddenPointers(under view: UIView) {
        guard let hub = PointerHub.existing(self), !hub.active.isEmpty else { return }
        let owners = hub.active.values.compactMap(\.owner).filter { $0.view?.isDescendant(of: view) == true }
        for owner in owners { owner.handOff(leavingSubtree: view) }
    }
    /// Cancel the active pointer contact for `touch` (e.g. a begun pan retired
    /// mid-drag after its view detached).
    func cancelPointer(for touch: UITouch) {
        guard let hub = PointerHub.existing(self) else { return }
        let key = ObjectIdentifier(touch)
        guard let contact = hub.active.removeValue(forKey: key) else { return }
        hub.standby.removeValue(forKey: key)
        let modifiers = contact.owner?.modifierFlags ?? []
        contact.owner?.contacts.removeValue(forKey: key)
        contact.owner = nil
        PointerRecognizer.finish(contact, kind: .cancel, modifiers: modifiers)
    }
    /// A node became authored-inert mid-contact: cancel any begun pan or active
    /// pointer holder that is now inert once the batch completes, leaving
    /// unaffected fingers intact.
    func cancelInertPointers(under inertRoot: NodeView) {
        let hasActivePointer = PointerHub.existing(self)?.active.isEmpty == false
        let hasBegunPan = views.values.contains { $0.layoutPanOrigin != nil && $0.isDescendant(of: inertRoot) }
        guard hasActivePointer || hasBegunPan else { return }
        afterBatch { [weak self] in self?.cancelInertContacts() }
    }
    private func cancelInertContacts() {
        let deadPans = views.values.filter { $0.layoutPanOrigin != nil && !SwipeInput.allows($0) }
        for panView in deadPans {
            panView.layoutPanOrigin = nil
            if let pan = panView.layoutPanRecognizer as? ContactLayoutPan {
                pan.cancelPointer()
                pan.isEnabled = false; pan.isEnabled = true
            }
            if views[panView.id] === panView { panRelease(panView.id, 0, 0) }
        }
        guard let hub = PointerHub.existing(self), !hub.active.isEmpty else { return }
        let dead = hub.active.filter { _, contact in
            guard let node = contact.node, views[node.id] === node else { return false }
            return contact.relayed ? node.authoredInert : node.inert
        }
        for (key, contact) in dead {
            guard hub.active[key] === contact else { continue }
            hub.active.removeValue(forKey: key)
            hub.standby.removeValue(forKey: key)
            let modifiers = contact.owner?.modifierFlags ?? []
            contact.owner?.contacts.removeValue(forKey: key)
            contact.owner = nil
            PointerRecognizer.finish(contact, kind: .cancel, modifiers: modifiers)
        }
    }
}
#elseif os(tvOS)
import UIKit

extension UIView {
    var isHiddenOrHiddenAncestor: Bool {
        sequence(first: self, next: \.superview).contains(where: \.isHidden)
    }
}

// tvOS touches no node: the Siri Remote moves focus (`RemoteTVOS.swift`), so
// nothing goes down on a node and no observer is installed.
final class PointerRecognizer: UIGestureRecognizer {
    var idle: Bool { true }
}

extension NodeView {
    func syncPointerRecognizer() {}
    func handOffPointerContacts() {}
    func releasePointerPresses() { WindowPresses.shared.cancelHolds(under: self) }
}

extension Presenter {
    func isTouchedSource(_ view: UIView) -> Bool { false }
    func handOffHiddenPointers(under view: UIView) {}
    func cancelInertPointers(under inertRoot: NodeView) {}
}
#endif

#if os(iOS) || os(tvOS)
import UIKit

private final class TouchDownHit {
    weak var node: NodeView?
    let id: UInt32
    let incarnation: UInt64
    init(_ node: NodeView) { self.node = node; id = node.id; incarnation = node.incarnation }
    var isStale: Bool {
        guard let node, let presenter = node.presenter else { return true }
        return node.id != id || node.incarnation != incarnation || presenter.views[id] !== node
    }
}

/// Passive scroll-view touch observer that stamps each touch's hit incarnation at
/// touch-down before `UIScrollView` delays delivery to content views.
final class TouchStampRecognizer: UIGestureRecognizer, UIGestureRecognizerDelegate {
    init() {
        super.init(target: nil, action: nil)
        cancelsTouchesInView = false; delaysTouchesBegan = false; delaysTouchesEnded = false
        delegate = self
    }
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        for t in touches { Presenter.noteTouchDown(t) }
    }
    override func canPrevent(_ preventedGestureRecognizer: UIGestureRecognizer) -> Bool { false }
    override func canBePrevented(by preventingGestureRecognizer: UIGestureRecognizer) -> Bool { false }
    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
}

/// The responder hop taken on down, not a gesture recognizer. Weak view and
/// touch references leave UIKit's original hit and contact lifetime intact.
package final class PressContact {
    weak var touch: UITouch?
    package let incarnation: UInt64
    weak var responder: UIResponder?
    package weak var responderContact: PressContact?
    var responderIncarnation: UInt64?
    var responderUsesCanvas = false
    /// Whether this contact’s down was taken here rather than forwarded.
    var ownsPress = false
    var cancelled = false
    var cancelledByReparenting = false
    /// A handlerless custom invoker's look, independent of the forwarded press: nil when it owns none.
    var invokerLook: Bool?
    /// Bubbled in from a presentation's mount to a logical ancestor behind
    /// it, which is inert behind the presentation but still hears a click
    /// bubbling from it (HTML: inertness keeps a node from being the target,
    /// not its listeners from the bubbling), unless authored inert.
    var bubbled = false
    var path: PressPath?
    var layoutHit: LayoutHit?
    init(_ touch: UITouch, incarnation: UInt64) {
        self.touch = touch; self.incarnation = incarnation
    }
    var destination: UIResponder? {
        guard let responder else { return nil }
        if let node = responder as? NodeView {
            guard node.incarnation == responderIncarnation, node.presenter?.views[node.id] === node else { return nil }
            if !responderUsesCanvas {
                guard let responderContact, node.pressContact === responderContact else { return nil }
            }
        }
        return responder
    }
    var routeActive: Bool {
        guard !cancelled else { return false }
        guard responderIncarnation != nil else { return true }
        guard let destination else { return false }
        if responderUsesCanvas { return true }
        guard let node = destination as? NodeView, let downstream = responderContact,
              node.pressContact === downstream else { return false }
        return downstream.routeActive
    }
    var routesToCanvas: Bool { responderUsesCanvas || responderContact?.routesToCanvas == true }
    package var routesBubbledPress: Bool { bubbled || responderContact?.routesBubbledPress == true }
}

extension NodeView {
    private func setInvokerLook(_ contact: PressContact, _ inside: Bool?) {
        guard contact.invokerLook != inside else { return }
        contact.invokerLook = inside
        if !holds("active") { showPress(pressed || overlayHoldsPress || inside == true) }
    }

    var hasPressContact: Bool { pressContact.map { !$0.cancelled } ?? false }
    /// Whether `touch` belongs to a logically cancelled press contact on an
    /// enabled node (not a plain tap on a disabled node).
    package func isCancelledPressTouch(_ touch: UITouch) -> Bool {
        pressContact?.touch === touch && pressContact?.cancelled == true && !disabled
    }
    /// UIView forwards to `next`. Only Exact's inserted overflow wrapper is
    /// skipped: UIScrollView otherwise swallows the authored ancestor's down.
    private var pressResponder: UIResponder? {
        // A lifted root leaves UIKit's presentation for its authored parent,
        // which may be a scroller's `ScrollView` or one of Exact's containers.
        var responder = next
        if let presenter, let parent = presenter.pressParent(of: self), parent !== superview { responder = parent }
        // Exact's own containers (a clip box, a scroller's content, a material or glass effect
        // and its content view) are no step: a container swap keeps the route.
        while let view = responder as? UIView, view is PlainView || view is ScrollContent || view is UIVisualEffectView
                || (view.superview as? UIVisualEffectView)?.contentView === view {
            responder = view.next
        }
        if let scroll = responder as? ScrollView, let owner = scroll.superview as? NodeView, owner.scroll === scroll { return owner }
        return responder
    }
    /// Whether a touch is inside what it presses this node through: its own
    /// box (`pressInside`), or, bubbled out of a sheet, the content it hit
    /// (`Presenter.pressBox`).
    private func pressLands(_ touch: UITouch) -> Bool {
        guard let start = touch.view.map({ Self.innermost($0) ?? $0 }), let box = presenter?.pressBox(of: self, from: start), box !== self else {
            return pressInside(touch)
        }
        if let node = box as? NodeView { return node.pressInside(touch) }
        return box.bounds.contains(touch.location(in: box))
    }
    private func currentPressContact(_ touches: Set<UITouch>) -> PressContact? {
        guard let contact = pressContact, contact.incarnation == incarnation, let held = contact.touch,
              touches.contains(where: { $0 === held }) else { return nil }
        if contact.layoutHit?.isLive == false { cancelPressContact() }
        if let path = contact.path, let presenter {
            if !path.isLive(in: presenter) { cancelPressContact() }
        } else if disabled || (contact.bubbled ? authoredInert : inert) { cancelPressContact() }
        return contact.cancelled ? nil : contact
    }
    /// Retirement, reparenting and disable cancel the old chain while its
    /// identities are still available. A late terminal callback cannot clear
    /// a new contact or a new incarnation's feedback.
    package func cancelPressContact(reparenting: Bool = false) {
        let hit = promotedLayoutHit
        promotedLayoutHit = nil
        hit?.cancel()
        if !reparenting { pressCancellationEpoch &+= 1 }
        recognizedPress?.cancel()
        guard let contact = pressContact, !contact.cancelled, contact.incarnation == incarnation else { return }
        contact.cancelled = true
        contact.cancelledByReparenting = reparenting
        setInvokerLook(contact, nil)
        pressed = overlayHoldsPress; inlinePressed = nil; linkPressed = nil; svgPressed = nil
        if let touch = contact.touch { _ = canvasTouches([touch], phase: "cancel", event: nil) }
        if contact.responderUsesCanvas, let touch = contact.touch {
            contact.destination?.touchesCancelled([touch], with: nil)
        } else if let node = contact.destination as? NodeView {
            node.cancelPressContact()
        } else if let touch = contact.touch { contact.destination?.touchesCancelled([touch], with: nil) }
    }
    func cancelPressContactsInSubtree() {
        func cancel(_ view: UIView) {
            if let node = view as? NodeView { node.pressEpoch &+= 1; node.cancelPressContact() }
            for child in view.subviews { cancel(child) }
        }
        cancel(self)
    }
    /// Surface controls accept descendant touches, but never ones forwarded
    /// out of a presentation. Keep that decision after cancellation/reparenting.
    private func canvasTouches(_ touches: Set<UITouch>, phase: String, event: UIEvent?) -> Bool {
        if touches.isEmpty, pressContact?.bubbled == true { return false }
        let bubbled = touches.contains { touch in
            if phase != "down", let contact = pressContact, contact.touch === touch { return contact.bubbled }
            return touch.view.flatMap { start in presenter.map { $0.pressBox(of: self, from: start) !== self } } ?? false
        }
        guard !bubbled else { return false }
        return ((isSurfaceControl || ownsSurfaceControl) ? inputCanvas?.canvasInput : canvasInput)?.touches(touches, phase: phase, source: self, event: event) == true
    }
    private var hasLivePressContact: Bool {
        guard let contact = pressContact, !contact.cancelled, contact.incarnation == incarnation,
              let held = contact.touch else { return false }
        return held.phase != .ended && held.phase != .cancelled
    }

    // Press: a touch down and up inside the bounds. A node without a
    // handler passes the touch up the captured responder chain,
    // so a touch on a button's text reaches the button, as a DOM click
    // bubbles. A pan cancels it (the scroll view's `canCancelContentTouches`):
    // scroll always wins.
    package override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        presenter?.focusByKeyboard = false
        #if EXACT_AGENT
        if TouchLog.recording { TouchLog.reach(touches) }
        #endif
        if canvasTouches(touches, phase: "down", event: event) {
            HeldState.input(at: self)
            presenter?.supersedePress()
            return
        }
        // `press` stays single-pointer when multi-touch is enabled for `pointer*` observers (#3002).
        if hasLivePressContact { return }
        let layoutHit = touches.first.flatMap { touch in
            touch.view.flatMap { LayoutHits.touched($0, at: touch.location(in: nil)) }
        }
        HeldState.input(at: self) // (ExactWindow's too: a contact on a held node lets its hold go, HeldState.swift)
        presenter?.supersedePress()
        guard let livePresenter = presenter, livePresenter.views[id] === self,
              !touches.contains(where: { livePresenter.cancelledPressTouches.contains($0) || Presenter.touchHitStale($0) }) else { cancelPressContact(); return }
        guard let touch = touches.first else { return }
        cancelPressContact()
        let contact = PressContact(touch, incarnation: incarnation)
        contact.bubbled = touch.view.flatMap { start in presenter.map { $0.pressBox(of: self, from: start) !== self } } ?? false
        pressContact = contact
        contact.layoutHit = layoutHit
        if touch.view === self { contact.layoutHit?.capture(contact, at: self) }
        if layoutHit?.isLive == false { cancelPressContact(); return }
        if contact.bubbled, let presenter, let start = touch.view {
            let path = PressPath(from: start, to: self, presenter: presenter)
            contact.path = path
            if !path.isLive(in: presenter) { cancelPressContact(); return }
        }
        guard !disabled, !(contact.bubbled ? authoredInert : inert) else { cancelPressContact(); return }
        if !contact.bubbled, let target = presenter?.svg?.target(id, at: local(touch.location(in: nil))) {
            svgPressed = target; return
        }
        if !contact.bubbled, let run = inlineActivationTarget(at: local(touch.location(in: nil))) {
            inlinePressed = run.id; return
        }
        // A Markdown run's link has no view of its own (MarkupRuns): its target is the press.
        if !contact.bubbled, let href = inlineLink(at: local(touch.location(in: nil))) { linkPressed = href; return }
        if handlers.contains("press") || defaultLink != nil || presenter?.menus.closesPresentedContent(self) == true
            || contact.bubbled && isNativeButton && presenter?.invocation(of: self) != nil {
            contact.ownsPress = true
            pressed = true
        } else {
            if !isNativeButton, presenter?.showsPopoverPress(of: self) == true {
                setInvokerLook(contact, true)
            }
            contact.responder = pressResponder
            contact.responderIncarnation = (contact.responder as? NodeView)?.incarnation
            if let node = contact.responder as? NodeView {
                contact.responderUsesCanvas = node.isSurfaceControl && node.inputCanvas?.canvasInput != nil
                    && (presenter?.pressBox(of: node, from: touch.view ?? self) ?? node) === node
            }
            contact.responder?.touchesBegan(touches, with: event)
            if let node = contact.responder as? NodeView, node.incarnation == contact.responderIncarnation,
               let downstream = node.pressContact, downstream.touch === touch { contact.responderContact = downstream }
        }
    }
    package override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        if canvasTouches(touches, phase: "move", event: event) { return }
        guard let contact = currentPressContact(touches) else { return }
        inlinePressed = nil; linkPressed = nil
        if contact.invokerLook != nil { setInvokerLook(contact, contact.touch.map(pressLands) ?? false) }
        if contact.ownsPress { pressFollows(inside: overlayHoldsPress || (contact.touch.map(pressLands) ?? false)) } else { contact.destination?.touchesMoved(touches, with: event) }
    }
    package override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        if canvasTouches(touches, phase: "up", event: event) { return }
        // Ignore a secondary touch lifting while another touch holds this node's single-pointer press.
        if hasLivePressContact && !(pressContact?.touch.map(touches.contains) ?? false) { return }
        #if os(iOS)
        if let presenter, let t = pressContact?.touch ?? touches.first {
            if presenter.textSelection.dismissedSelection(for: t) {
                cancelPressContact()
                return
            }
            if presenter.textSelection.hasActiveSelection,
               let view = t.view, !presenter.textSelection.owns(view),
               !presenter.contextRetainsFocus(self),
               !presenter.cancelledPressTouches.contains(t),
               !Presenter.touchHitStale(t),
               !isCancelledPressTouch(t) {
                let selectedTarget = presenter.textSelection.hasSelection(in: self)
                    || presenter.textSelection.hasSelection(in: view)
                presenter.textSelection.clear()
                if selectedTarget {
                    cancelPressContact()
                    return
                }
            }
        }
        #endif
        guard let contact = currentPressContact(touches) else { return }
        let heldTouch = contact.touch
        // Its press may have removed the overlay that held the look with it,
        // which left the look to this contact: the look is the overlay's alone now.
        defer {
            if pressContact === contact {
                setInvokerLook(contact, nil)
                pressContact = nil
                if pressed != overlayHoldsPress { pressed = overlayHoldsPress }
            }
        }
        // A lift the route no longer takes is the route's cancel. Without it each node between this one and
        // the one whose press was refused or cancelled keeps its contact, and a custom invoker its look.
        guard contact.routeActive else { contact.destination?.touchesCancelled(touches, with: event); return }
        guard !disabled else { pressed = false; inlinePressed = nil; linkPressed = nil; svgPressed = nil; return }
        if let target = svgPressed {
            svgPressed = nil
            if let touch = heldTouch, presenter?.svg?.target(id, at: local(touch.location(in: nil))) == target { activateSvg(target, input: touch.pressInput) }
            return
        }
        if let run = inlinePressed {
            inlinePressed = nil
            if let touch = heldTouch {
                let point = touch.location(in: nil)
                if inlineActivationTarget(at: local(point))?.id == run { _ = activateInline(run, at: point, input: touch.pressInput) }
            }
            return
        }
        if let href = linkPressed {
            linkPressed = nil
            if let touch = heldTouch, inlineLink(at: local(touch.location(in: nil))) == href, !pressReaderAtom(href) { presenter?.session?.follow(href) }
            return
        }
        // Resolve before focus changes, as `activate` does: the field losing
        // it lowers the keyboard, and under `resizes-content` that moves this
        // control (a composer's toolbar) out from under the finger at once.
        let ownsPress = contact.ownsPress
        let inside = ownsPress && (heldTouch.map(pressLands) ?? false)
        // The press's target settles the focus, its hit resolved, from the
        // node the touch landed in; a touch that presses nothing settles it
        // where it landed (`focusForPress`), unless it landed in UIKit's views
        // of a controller the node hosts (the floating search bar, a bar, a
        // column's container), whose touches UIKit forwards up the responder
        // chain and which leave the focus where it is.
        let landing = Self.landing(heldTouch?.view ?? self)
        let touched = landing.node ?? self, touchedRef = NodeRef(wrappedValue: touched), touchedID = touched.id
        var handoff: PressHandoff?
        defer { handoff?.dispatched() }
        if ownsPress || (touched === self && !pressesAnAncestor && !contact.routesToCanvas && !landing.inHostedController) {
            handoff = touched.focusForPress(target: ownsPress ? self : nil)
            handoff?.point = heldTouch?.location(in: nil)
        }
        guard pressContact === contact, incarnation == contact.incarnation else { return }
        if let path = contact.path, let presenter, !path.isLive(in: presenter) { cancelPressContact(); return }
        // Focus can move the pressed button into a new parent after `inside`
        // was resolved. Its original hit still owns this up while it remains
        // the same enabled node; an earlier move or a retired hit does not.
        let capturedHit = touched === self || (touched.isDescendant(of: self)
            && touched.presenter?.views[touched.id] === touched && touched.pressContact?.touch === contact.touch
            && touched.pressContact?.cancelled == false && !touched.disabled && !touched.inert)
        let movedByFocus = ownsPress && capturedHit && contact.cancelledByReparenting
            && presenter?.views[id] === self && !disabled && !inert
        guard !contact.cancelled || movedByFocus else { return }
        guard ownsPress else {
            if touched === self, !pressesAnAncestor, !contact.routesToCanvas, heldTouch.map(pressInside) == true {
                presenter?.menus.activating(from: touched, pressing: nil) { contact.destination?.touchesEnded(touches, with: event) }
            } else { contact.destination?.touchesEnded(touches, with: event) }
            return
        }
        let lands = inside && pressContact === contact && incarnation == contact.incarnation && (!contact.cancelled || movedByFocus) && presenter?.views[id] === self
        // A tap on a list's row selects its cell before the press runs, and
        // the cell stays selected under a screen the press pushed (LLP 1115.000 D16).
        let cells = presenter?.rowCells, screen = cells?.screen(of: self)
        let row = lands ? cells?.select(self) : nil
        if lands {
            let held = KeyCodes.held(event?.modifierFlags ?? []), at = heldTouch?.location(in: nil), input = heldTouch?.pressInput, bubbled = contact.bubbled
            let pressedRef = NodeRef(wrappedValue: self), pressedID = id
            var ranImmediately = false
            var deferred = false
            pressAfterDoubleTap(from: touched) {
                ranImmediately = true
                guard let self = pressedRef.wrappedValue,
                      let presenter = self.presenter,
                      self.id == pressedID, presenter.views[pressedID] === self,
                      !self.disabled, !(bubbled ? self.authoredInert : self.inert) else {
                    if !deferred, let self = pressedRef.wrappedValue { self.pressed = self.overlayHoldsPress }
                    return
                }
                let deliver = { presenter.press(pressedID, held: held, at: at, input: input, bubbled: bubbled) }
                let run = {
                    if let touched = touchedRef.wrappedValue, touched.id == touchedID, presenter.views[touchedID] === touched {
                        _ = presenter.menus.activating(from: touched, pressing: self, deliver)
                    } else {
                        presenter.menus.withoutInvocation(of: self, deliver)
                    }
                }
                // A grouped list's custom row's press runs as its cell's selection, when it runs (LLP 1084 §4);
                // clear `pressed` inside `pressSelected` so its held selection hands off without deselecting first.
                let clearPress = { if !deferred { self.pressed = self.overlayHoldsPress } }
                if presenter.groupedLists?.pressSelected(self, { clearPress(); run() }) != true {
                    clearPress()
                    run()
                }
            }
            if !ranImmediately { deferred = true; pressed = overlayHoldsPress }
        } else {
            pressed = overlayHoldsPress
        }
        if let row { cells?.ran(row, on: screen) }
    }
    package override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        if canvasTouches(touches, phase: "cancel", event: event) { return }
        if touches.isEmpty { cancelPressContact(); pressed = overlayHoldsPress; return }
        guard let contact = currentPressContact(touches) else { return }
        contact.cancelled = true
        setInvokerLook(contact, nil)
        inlinePressed = nil; linkPressed = nil; svgPressed = nil
        pressed = overlayHoldsPress
        if !contact.ownsPress { contact.destination?.touchesCancelled(touches, with: event) }
    }

    /// A press delivered by the rule a touch gets: to this node when it has
    /// a handler, else to the nearest ancestor with one, if the point (in
    /// the window) is inside that node's box. The agent's `tap` and
    /// VoiceOver's activation come here — UIKit offers no public touch
    /// synthesis.
    @discardableResult
    func activate(at windowPoint: CGPoint) -> NodeView? {
        // An SVG element under the point takes it (LLP 1055.000 D17).
        if kind == "svg", let element = presenter?.svg?.target(id, at: local(windowPoint)) { activateSvg(element); return self }
        let target = activationTarget(at: windowPoint), consumed = controlTakesTouch(at: windowPoint)
        if target == nil, !takesPress, consumed { return nil }
        let bubbled = target.map { (presenter?.pressBox(of: $0, from: self) ?? $0) !== $0 } ?? false
        if let target, !bubbled, target.isSurfaceControl { return target.control("down") && target.control("up") ? target : nil }
        // VoiceOver's activation of a focused opener hands its focus on as a tap's does.
        let handoff = target.flatMap { $0.presenter?.beginPress(control: $0.textArea ?? $0.field ?? $0) }
        defer { handoff?.dispatched() }
        let invoker = presenter?.menus.activating(from: self, pressing: target, consumed: consumed) {
            if let target { target.presenter?.press(target.id, bubbled: bubbled) }
        }
        return target ?? invoker
    }

    func activateSvg(_ element: UInt32, held: String = "", input: PressInput? = nil) {
        presenter?.menus.activating(from: self, pressing: nil) { presenter?.press(element, held: held, input: input) }
    }

    /// `handoff`: VoiceOver's activation, which hands the press's focus on as a tap's does (`activate(at:)`).
    func activateKey(_ name: String, handoff: Bool = false) -> Bool {
        if isFirstResponder || projectedReorderResponder()?.isFirstResponder == true, !formDisabled, !inert, presenter?.reorders.key(self, name) == true { return true }
        guard !disabled, name == "Enter" || (name == " " && linkDestination == nil && UIDevice.current.userInterfaceIdiom != .tv) else { return false }
        #if os(iOS)
        if isButton, let presenter, presenter.invocation(of: self) != nil || presenter.menus.invoker(from: self) === self {
            guard !inert else { return false }
            // Keyboard activation has no hit test; menu overlays own only touches.
            var target: NodeView?, at: UIView? = self, declared = false
            while let view = at {
                if let n = view as? NodeView {
                    // Past a declaration, inertness is the shown tree's (LLP 1013.002 D1).
                    if n.disabled || !declared && n.authoredInert { break }
                    if n.takesPress(bubbled: presenter.pressBox(of: n, from: self) !== n) { target = n; break }
                }
                declared = declared || presenter.declaredParent(of: view) != nil
                at = presenter.pressParent(of: view)
            }
            let pressHandoff = handoff ? presenter.beginPress(control: self) : nil
            defer { pressHandoff?.dispatched() }
            presenter.menus.activating(from: self, pressing: target) {
                if let target { presenter.press(target.id, bubbled: presenter.pressBox(of: target, from: self) !== target) }
            }
            return true
        }
        // A handlerless native button that names no popover or command target presses the ancestor its centre shows
        // inside, as its control's action does (LLP 1069.011 D4), with no focus handed on, as a key's press hands none; it
        // takes the key whether or not that finds one, so no ancestor's own key path presses past the test
        if isNativeButton, !takesPress, let presenter {
            if !inert, let target = activationTarget(at: convert(CGPoint(x: bounds.midX, y: bounds.midY), to: nil)) {
                presenter.press(target.id, bubbled: presenter.pressBox(of: target, from: self) !== target)
            }
            return true
        }
        #endif
        guard handlers.contains("press") || defaultLink != nil else { return false }
        presenter?.press(id)
        return true
    }
    /// Whether a press is this node's own: a `press` handler, a link, a
    /// presented menu's closer, a surface control or a native button that
    /// invokes a command or a popover. A touch stops at the first such node
    /// from the one it hit up; a surface control alone takes no bubbled press.
    var takesPress: Bool { takesPress(bubbled: false) }
    /// The button over this invoker still holds its press look when a press contact ends.
    var overlayHoldsPress: Bool { presenter?.menus.overlayHoldsPress(self) ?? false }
    func takesPress(bubbled: Bool) -> Bool {
        handlers.contains("press") || defaultLink != nil || presenter?.menus.closesPresentedContent(self) == true || (!bubbled && isSurfaceControl)
            || isNativeButton && presenter?.invocation(of: self) != nil
    }
    /// Resolve before focus changes: a keyboard resize can move the control.
    func activationTarget(at windowPoint: CGPoint) -> NodeView? {
        guard !inert else { return nil }
        if !takesPress, controlTakesTouch(at: windowPoint) { return nil }
        var v: UIView? = self, declared = false
        while let cur = v {
            // Past a declaration, inertness is the shown tree's, which the hit read (LLP 1013.002 D1).
            if let n = cur as? NodeView, n.disabled || !declared && n.authoredInert { return nil }
            if let n = cur as? NodeView {
                let box = presenter?.pressBox(of: n, from: self) ?? n
                if n.takesPress(bubbled: box !== n) {
                    guard (box as? NodeView)?.pressInside(at: windowPoint) ?? box.bounds.contains(box.convert(windowPoint, from: nil)) else { return nil }
                    return n
                }
            }
            declared = declared || presenter?.declaredParent(of: cur) != nil
            v = presenter?.pressParent(of: cur) ?? cur.superview
        }
        return nil
    }
    /// A native control takes its own hit area; padding that hits its
    /// NodeView forwards the touch. A native button's action still bubbles.
    func controlTakesTouch(at windowPoint: CGPoint) -> Bool {
        guard let hit = window?.hitTest(windowPoint, with: nil), hit.isDescendant(of: self) else { return false }
        var at: UIView? = hit, takesHit = false
        while let cur = at, !(cur is NodeView) {
            takesHit = takesHit || cur === field || (cur as? UIControl)?.isEnabled == true && !(cur is NativeButtonIOS)
            #if os(iOS)
            takesHit = takesHit || (cur as? UITextView)?.isEditable == true
            #endif
            at = cur.superview
        }
        return at === self && takesHit
    }
    /// VoiceOver's activation, the person's act (LLP 1123 D6).
    package override func accessibilityActivate() -> Bool {
        ExactSession.personAct(at: self) {
            #if os(iOS)
            if isButton, presenter?.invocation(of: self) != nil || presenter?.menus.invoker(from: self) === self { return activateKey("Enter", handoff: true) }
            #endif
            return activate(at: convert(CGPoint(x: bounds.midX, y: bounds.midY), to: nil)) != nil
        }
    }
}
extension NodeView {
    /// A press's one focus decision, before any of its callbacks, walking from the node it landed in (this one)
    /// up to its target, or the whole way with none: the innermost node that asked for focus takes it, as a click
    /// focuses the nearest focusable ancestor; with none, the text editing under way ends, as a click on a button
    /// blurs a page's input, and any other focus stays, as UIKit's buttons leave the first responder. Under
    /// `retainFocus`, or past a disabled node, the press changes nothing.
    /// The press's handoff begins first, so an autofocus its `focus` handler
    /// mounts may take the focus; the caller tells it when the press's
    /// dispatch has returned (PressHandoffIOS). `presents`: the press opens
    /// UIKit's own surface over the screen (a date picker's popover), which
    /// ends the editing in UIKit's search results too.
    package func focusForPress(target: NodeView?, presents: Bool = false) -> PressHandoff? {
        guard let presenter else { return nil }
        let handoff = presenter.beginPress(control: target.map { $0.textArea ?? $0.field ?? $0 })
        guard !presenter.contextRetainsFocus(self) else { return handoff }
        // A press whose `pointerdown` an action prevented moves no focus, nor ends the editing there (LLP 1005 §3);
        // what was typed is committed (`change`), as every press commits it on the Mac.
        if keepsFocus(from: self) {
            // Not while an input method composes: the confirmed text commits at its end, as the Mac waits for it.
            if let id = presenter.edited, let field = presenter.views[id], (field.field?.markedTextRange ?? field.textArea?.markedTextRange) == nil,
               let text = field.field?.text ?? field.textArea?.text {
                presenter.commitEdit(id, text, change: field.handlers.contains("change"))
            }
            return handoff
        }
        let bubbled = target.map { presenter.pressBox(of: $0, from: self) !== $0 } ?? false
        var at: UIView? = self
        while let view = at, view !== presenter.viewport, view !== presenter.documentMount, view !== presenter.fixedOverlay.viewportHolder {
            if let node = view as? NodeView {
                if node.disabled { return handoff }
                if node.focusesOnPress {
                    handoff.control = node
                    if !node.isFirstResponder { node.becomeFirstResponder() }
                    return handoff
                }
                if node === target { break }
            }
            // Focus stays in the content the touch hit. In particular, a
            // press bubbling out of a dialog cannot blur the page's field. A
            // node lifted over the tab container stays in its parent's
            // content (LLP 1083.000 D4).
            if bubbled, presenter.listenerParent(of: view) !== presenter.layoutParent(of: view) {
                view.endEditing(true)
                return handoff
            }
            at = presenter.layoutParent(of: view)
        }
        guard presenter.hasKeyboardEditor else { return handoff }
        // A button keeps the keyboard and its field, as a `UIButton` leaves
        // the first responder alone: what was typed is committed (`change`),
        // as the web's blur commits it, and the field is not blurred. Ground
        // that presses nothing ends the editing, as a hand-built screen's
        // tap on its background does, except in UIKit's search results,
        // which leave their search field editing (`endEditing(pressed:)`).
        if let target, target.actsAsButton || target.isNativeButton {
            // The focus the press leaves is the editor's, which an autofocus
            // the press mounts may take, as it took the button's (`pressHandsOff`).
            if let editor = presenter.views.values.lazy.compactMap({ $0.textArea.map { $0 as UIView } ?? $0.field.map { $0 as UIView } }).first(where: \.isFirstResponder) {
                handoff.control = editor
            }
            if let id = presenter.edited, let field = presenter.views[id], let text = field.field?.text ?? field.textArea?.text {
                presenter.commitEdit(id, text, change: field.handlers.contains("change"))
            }
            return handoff
        }
        presenter.endEditing(pressed: presents ? nil : self)
        return handoff
    }
    /// A finger's touch bubbling from this node reaches a node it pressed
    private var pressesAnAncestor: Bool {
        var at = presenter?.pressParent(of: self) ?? superview
        while let view = at { if (view as? NodeView)?.pressed == true { return true }; at = presenter?.pressParent(of: view) ?? view.superview }
        return false
    }
    /// The node a touch landed in: its view, or that view's nearest node
    package static func innermost(_ view: UIView) -> NodeView? { landing(view).node }
    /// The node a touch on `view` landed in, and whether it landed in UIKit's views of a controller that node hosts
    /// rather than in Exact's: a controller's root view comes before the node. Any hosted controller counts, an app's or
    /// a package's screen and a native view's safe-area controller (LLP 1123 D15) included, but a route's own view, the
    /// mount its controller shows (`RouteController`), is Exact's ground beside a route that does not fill its block.
    package static func landing(_ view: UIView) -> (node: NodeView?, inHostedController: Bool) {
        var at: UIView? = view, prior: UIView?, hosted = false, routeGround = false
        while let candidate = at {
            if let node = candidate as? NodeView { return (node, hosted && !routeGround) }
            if candidate is PresentationMount, candidate.next is UIViewController,
               candidate === view || (prior === view && view is Viewport) {
                routeGround = true
            }
            hosted = hosted || candidate.next is UIViewController
            prior = candidate
            at = candidate.superview
        }
        return (nil, hosted && !routeGround)
    }
}
#endif

#if os(iOS) || os(tvOS)
extension NodeView {
    /// Whether `view` keeps out of the focus a touch whose `pointerdown` an
    /// action prevented (`Presenter.preventedTouches`): the view it went down
    /// on, and those it is in, until a turn after its lift (LLP 1005 §3).
    /// An action's own `focus()` (`Presenter.authoredFocus`) still reaches it.
    package func keepsFocus(from view: UIView) -> Bool {
        guard presenter?.authoredFocus != true else { return false }
        return presenter?.preventedTouches.allObjects.contains { touch in touch.view.map { $0 === view || $0.isDescendant(of: view) } ?? false } ?? false
    }
}
#endif
