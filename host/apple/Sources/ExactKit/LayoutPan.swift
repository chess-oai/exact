// @ref LLP 1043.000 §3 D8 — recognized deltas commit ordinary application state.
// No motion token, release animation or second geometry owner. Cancellation keeps
// the last committed position. Coordinates are viewport CSS pixels on every host.
// @ref LLP 1057 §10.6 — a pan that began ends once with `panrelease(vx, vy)`, after
// its last delta: UIKit's velocity on iOS, the engine's tracker on AppKit (LLP
// 1057.001 §3). A cancelled contact releases at rest; one that never began, nothing.
#if os(macOS)
import AppKit
final class MouseLayoutPan {
    weak var presenter: Presenter?
    private(set) weak var candidate: NodeView?
    private var last = CGPoint.zero
    private(set) var active = false
    private var escape: Any?
    private var inactive: NSObjectProtocol?
    init(_ presenter: Presenter) {
        self.presenter = presenter
        escape = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            if event.keyCode == 53, let self, event.window === self.presenter?.viewport.window {
                let hadPan = self.candidate != nil
                if hadPan || self.presenter?.pointerHolds == true || self.presenter?.mouseChain.earlyArea != nil { self.systemCancel() }
                if hadPan { return nil }
            }
            return event
        }
        inactive = NotificationCenter.default.addObserver(forName: NSWindow.didResignKeyNotification,
            object: nil, queue: .main) { [weak self] note in
                if let window = note.object as? NSWindow, window === self?.presenter?.viewport.window { self?.systemCancel() }
            }
    }
    /// A native tracking loop can leave a key in the queue until after the
    /// button's action. An Escape from inside that contact takes effect first.
    func trackingEnded(_ down: NSEvent) {
        guard presenter?.pointerHolds == true,
              let key = NSApp.nextEvent(matching: .keyDown, until: .distantPast, inMode: .eventTracking, dequeue: false),
              key.keyCode == 53, key.window === down.window, key.timestamp >= down.timestamp,
              key.timestamp <= (NSApp.currentEvent.flatMap { $0.type == .leftMouseUp ? $0.timestamp : nil } ?? ProcessInfo.processInfo.systemUptime) else { return }
        _ = NSApp.nextEvent(matching: .keyDown, until: .distantPast, inMode: .eventTracking, dequeue: true)
        systemCancel()
    }
    func systemCancel() {
        let view = candidate, release = active
        abandon()
        if let source = presenter?.pointerSource {
            presenter?.mouseChain.bubbledPress?.cancel()
            source.pressed = false
            source.inlinePressed = nil
            source.svgPressed = nil
            (presenter?.controls.controls[source.id] as? NativeButtonMac)?.cancelHeldContact()
            source.pointerReleased(nil, cancelled: true)
        }
        if let presenter, !presenter.mouseChain.earlyBubbling {
            if let area = presenter.mouseChain.earlyArea {
                presenter.mouseChain.earlyArea = nil
                area.earlyPressEnded()
            }
            presenter.flushDeferredBlurs()
        }
        if release, let view, let presenter, presenter.views[view.id] === view { presenter.panRelease(view.id, 0, 0) }
    }
    deinit {
        if let escape { NSEvent.removeMonitor(escape) }
        if let inactive { NotificationCenter.default.removeObserver(inactive) }
    }
    func down(_ node: NodeView, event: NSEvent) -> Bool {
        cancel()
        // A reader's declared selection owns its mouse drag.
        if node.selectsText && node.textSelectable && node.handlers.contains("selectionchange") { return false }
        var at: NSView? = node
        while let current = at {
            if let view = current as? NodeView {
                guard SwipeInput.allows(view) else { return false }
                if view.handlers.contains("pan") {
                    candidate = view
                    last = presenter!.viewport.convert(event.locationInWindow, from: nil)
                    presenter!.onPanSample?(true, Double(last.x), Double(last.y), event.timestamp)
                    return true
                }
                // An editor keeps the contact; a press between keeps it only
                // within the slop — the pan that begins takes the press (the
                // chain clears it), as a draggable element hears a drag that
                // starts on a button inside it (LLP 1057.001 rule 3; kanban F6).
                if view.field != nil || view.textArea != nil { return false }
            }
            at = current.superview
        }
        return false
    }
    func drag(_ event: NSEvent) -> Bool {
        guard let view = candidate else { return false }
        guard let presenter, presenter.views[view.id] === view,
              view.handlers.contains("pan"), SwipeInput.allows(view) else {
            let began = active
            abandon()
            if began, let presenter {
                if presenter.pointerHolds { presenter.cancelPointerForPan() }
                if presenter.views[view.id] === view { presenter.panRelease(view.id, 0, 0) }
            }
            return false
        }
        let point = presenter.viewport.convert(event.locationInWindow, from: nil)
        presenter.onPanSample?(false, Double(point.x), Double(point.y), event.timestamp)
        let dx = point.x - last.x, dy = point.y - last.y
        if !active && max(abs(dx), abs(dy)) <= Gesture.slop { return true }
        active = true; last = point
        presenter.selection.clear()
        if dx != 0 || dy != 0 { presenter.pan(view.id, Double(dx), Double(dy)) }
        return true
    }
    /// Taken only when the pan began: a contact that never left the slop is
    /// still the node's press (rule 4, as on the web and Linux).
    func up(_ event: NSEvent) -> Bool {
        if candidate != nil { _ = drag(event) }
        let took = active
        if took, let view = candidate, let presenter {
            let (vx, vy) = presenter.panVelocity?(event.timestamp) ?? (0, 0)
            presenter.panRelease(view.id, vx, vy)
        }
        abandon(); return took
    }
    /// Escape, the window resigning key, a node that stops panning or is
    /// retired: a contact that began and is still shown releases at rest.
    func cancel() {
        if active, let view = candidate, let presenter, presenter.views[view.id] === view { presenter.panRelease(view.id, 0, 0) }
        abandon()
    }
    /// Forget the contact without a release (a restart: its node is gone).
    func abandon() { candidate = nil; active = false }
    func retire(_ id: UInt32) {
        guard candidate?.id == id else { return }
        let began = active
        abandon()
        if began, let presenter, presenter.pointerHolds {
            presenter.afterBatch { [weak presenter] in presenter?.cancelPointerForPan() }
        }
    }
}
#elseif os(iOS) || os(tvOS)
import UIKit

// UIPanGestureRecognizer begins after its recognition threshold. Preserve the
// original contact, as the web and AppKit pans do, instead of losing that first
// distance when UIKit starts reporting translation (visible on slider thumbs).
final class ContactLayoutPan: UIPanGestureRecognizer {
    weak var owner: NodeView?
    private weak var contactPresenter: Presenter?
    private weak var startWindow: UIWindow?
    private var startPoint: CGPoint?
    private weak var contact: UITouch?
    private(set) weak var startView: UIView?
    var startWindowX: CGFloat? { startPoint?.x }
    func cancelPointer() {
        #if os(iOS)
        guard let contact else { return }
        if let presenter = contactPresenter ?? owner?.presenter {
            presenter.cancelPointer(for: contact)
        }
        for observer in contact.gestureRecognizers ?? [] { (observer as? PointerRecognizer)?.cancel(contact) }
        #endif
    }
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        if startPoint == nil, let touch = touches.first, let window = view?.window {
            startWindow = window
            contact = touch
            startView = touch.view
            contactPresenter = owner?.presenter
            startPoint = touch.location(in: window)
        }
        super.touchesBegan(touches, with: event)
    }
    func displacement(in viewport: UIView) -> CGPoint {
        guard let startWindow, startWindow === viewport.window, let startPoint else {
            return translation(in: viewport)
        }
        let start = viewport.convert(startPoint, from: startWindow)
        let current = location(in: viewport)
        return CGPoint(x: current.x - start.x, y: current.y - start.y)
    }
    override func reset() {
        super.reset()
        startWindow = nil; startPoint = nil; contact = nil; startView = nil; contactPresenter = nil
    }
}

extension NodeView {
    func updateLayoutPan() {
        if handlers.contains("pan"), layoutPanRecognizer == nil {
            let g = ContactLayoutPan(target: self, action: #selector(layoutPanning(_:)))
            g.owner = self
            #if !os(tvOS)
            g.maximumNumberOfTouches = 1
            #endif
            g.delegate = self
            addGestureRecognizer(g); layoutPanRecognizer = g
        } else if !handlers.contains("pan"), let g = layoutPanRecognizer {
            if let hold = panSwipeHold {
                panSwipeHold = nil; panSwipeTarget = nil; panSwipeArmed = false
                DispatchQueue.main.async { hold.cancel() }
            }
            retireActiveLayoutPan()
            removeGestureRecognizer(g); layoutPanRecognizer = nil; layoutPanOrigin = nil
        }
    }
    /// A begun pan whose node leaves the tree or drops its `pan` handler cancels
    /// any surviving pointer holders on the contact (`docs/contract-grammar.md`).
    func retireActiveLayoutPan() {
        #if os(iOS)
        guard layoutPanOrigin != nil else { return }
        layoutPanOrigin = nil
        guard let pan = layoutPanRecognizer as? ContactLayoutPan else { return }
        if let presenter {
            presenter.afterBatch { [weak pan] in pan?.cancelPointer() }
        } else {
            pan.cancelPointer()
        }
        #endif
    }
    /// Nearest ancestor hearing `pan` whose `touch-action` admits a horizontal drag of sign `dx`.
    private func horizontalPanAncestor(for dx: Double) -> NodeView? {
        guard let presenter else { return nil }
        var found: NodeView?
        _ = presenter.walkAuthoredAncestors(from: self, includeSelf: false) { node in
            if node.handlers.contains("pan"), SwipeInput.allows(node) {
                let action = node.style["touch_action"]?.string ?? "auto"
                if action == "auto" || action == "manipulation" || !node.allowsTouchPan(CGPoint(x: dx, y: 0)) {
                    found = node
                    return false
                }
            }
            return true
        }
        return found
    }
    /// Nearest descendant under `self` from `startView` hearing a one-sided swipe in `dx`'s direction.
    private func swipeChild(from startView: UIView?, startWindowX: CGFloat?, dx: Double) -> NodeView? {
        guard let presenter, let startView, let startWindowX, Double(startWindowX) >= Gesture.edge else { return nil }
        var found: NodeView?
        _ = presenter.walkAuthoredAncestors(from: startView, includeSelf: true) { node in
            if node === self || node.field != nil || node.textArea != nil { return false }
            let (right, left) = SwipeRecognition.directions(node.handlers)
            let matches = (dx > 0 && right && !left) || (dx < 0 && left && !right)
            if matches, !node.disabled, SwipeInput.allows(node), !node.allowsTouchPan(CGPoint(x: dx, y: 0)) {
                found = node
                return false
            }
            return !node.handlers.contains("press")
        }
        return found
    }
    func cancelSwipeAndHandoff() {
        let prior = swipeHold; swipeHold = nil; swipeArmed = false
        let handoff = swipeHandoffTarget; swipeHandoffTarget = nil; swipeHandoffX = 0
        if prior != nil || handoff != nil {
            DispatchQueue.main.async { [weak presenter] in
                prior?.cancel()
                if let handoff, let presenter, presenter.views[handoff.id] === handoff {
                    presenter.panRelease(handoff.id, 0, 0)
                }
            }
        }
    }
    /// A swipe's drag. A one-sided swipe hands what the finger moves past rest the other way to the nearest pan
    /// around it that takes that direction (`horizontalPanAncestor`), and takes it back as the finger returns.
    func handleSwipe(_ gesture: UIPanGestureRecognizer) {
        let translation = Double(gesture.translation(in: window).x)
        switch gesture.state {
        case .began:
            cancelSwipeAndHandoff()
            swipeOrigin = translation
            swipeHold = SwipeHold(self)
        case .changed:
            guard let hold = swipeHold else { return }
            let delta = translation - swipeOrigin
            let (right, left) = hold.directions
            let (own, excess) = hold.mapping.clamped(delta, right: right, left: left)
            if excess != 0 {
                guard hold.move(own) else { hold.cancel(); swipeHold = nil; return }
                swipeArmed = false
                let target = swipeHandoffTarget ?? horizontalPanAncestor(for: excess)
                if let target, let presenter, presenter.views[target.id] === target,
                   target.handlers.contains("pan"), SwipeInput.allows(target) {
                    swipeHandoffTarget = target
                    let dx = excess - swipeHandoffX
                    swipeHandoffX = excess
                    if dx != 0 { presenter.pan(target.id, dx, 0) }
                }
                return
            }
            if let target = swipeHandoffTarget, swipeHandoffX != 0,
               let presenter, presenter.views[target.id] === target {
                let back = -swipeHandoffX
                swipeHandoffX = 0
                presenter.pan(target.id, back, 0)
            }
            guard hold.move(own) else { hold.cancel(); swipeHold = nil; return }
            let armed = hold.armed(own)
            #if os(tvOS)
            swipeArmed = armed
            #else
            if armed != swipeArmed { swipeFeedback.selectionChanged(); swipeArmed = armed }
            #endif
        case .ended, .cancelled, .failed:
            let hold = swipeHold; swipeHold = nil; swipeArmed = false
            let handoff = swipeHandoffTarget, handoffX = swipeHandoffX
            swipeHandoffTarget = nil; swipeHandoffX = 0
            let delta = translation - swipeOrigin
            if let handoff, let presenter, presenter.views[handoff.id] === handoff {
                if handoffX != 0 {
                    hold?.finish(displacement: 0, fingerVelocity: 0, cancel: true)
                    let vx = gesture.state == .ended ? Double(gesture.velocity(in: presenter.port(of: handoff)).x) : 0
                    if presenter.views[handoff.id] === handoff { presenter.panRelease(handoff.id, vx, 0) }
                    return
                }
                presenter.panRelease(handoff.id, 0, 0)
            }
            hold?.finish(displacement: delta,
                fingerVelocity: Double(gesture.velocity(in: window).x), cancel: gesture.state != .ended)
        default: break
        }
    }
    @objc func layoutPanning(_ gesture: UIPanGestureRecognizer) {
        let held = HeldNode(self)
        if gesture.state == .began {
            layoutPanOrigin = .zero
            panSwipeTarget = nil; panSwipeHold?.cancel(); panSwipeHold = nil; panSwipeArmed = false
        }
        guard let origin = layoutPanOrigin else { return }
        if [.ended, .failed, .cancelled].contains(gesture.state) { layoutPanOrigin = nil }
        guard let presenter, held.live(in: presenter) != nil, SwipeInput.allows(self) else {
            // A contact that began and is cut short cancels surviving pointer holders
            // and, while the pan node is still shown, releases at rest.
            layoutPanOrigin = nil
            let hold = panSwipeHold; panSwipeHold = nil; panSwipeTarget = nil; panSwipeArmed = false
            hold?.cancel()
            if gesture.state != .began {
                if gesture.state != .ended { (gesture as? ContactLayoutPan)?.cancelPointer() }
                if let presenter, held.live(in: presenter) != nil { presenter.panRelease(held.id, 0, 0) }
            }
            gesture.isEnabled = false; gesture.isEnabled = true; return
        }
        let port = presenter.port(of: self)
        let contactPan = gesture as? ContactLayoutPan
        let p = contactPan?.displacement(in: port) ?? gesture.translation(in: port)
        // A pan whose `touch-action` leaves the other horizontal direction to the platform hands a drag back past
        // its start to the one-sided swipe under the finger (`swipeChild`), as that swipe hands its other
        // direction to this pan (`handleSwipe`): one finger reveals a row's reply and the list's times.
        let action = style["touch_action"]?.string ?? "auto"
        let directional = action != "auto" && action != "manipulation"
        let oppositeSwipe = directional && p.x != 0 && allowsTouchPan(CGPoint(x: p.x, y: 0))
        if [.began, .changed].contains(gesture.state), oppositeSwipe,
           let child = panSwipeTarget ?? swipeChild(from: contactPan?.startView, startWindowX: contactPan?.startWindowX, dx: Double(p.x)) {
            if origin.x != 0 {
                layoutPanOrigin = CGPoint(x: 0, y: p.y)
                presenter.pan(id, Double(-origin.x), 0)
            }
            if panSwipeHold == nil {
                panSwipeTarget = child
                panSwipeHold = SwipeHold(child)
            }
            if let hold = panSwipeHold {
                if hold.move(Double(p.x)) {
                    let armed = hold.armed(Double(p.x))
                    #if os(tvOS)
                    panSwipeArmed = armed
                    #else
                    if armed != panSwipeArmed { child.swipeFeedback.selectionChanged(); panSwipeArmed = armed }
                    #endif
                } else {
                    hold.cancel(); panSwipeHold = nil; panSwipeArmed = false
                }
            }
            return
        }
        if [.began, .changed].contains(gesture.state), let hold = panSwipeHold {
            _ = hold.move(0)
            panSwipeArmed = false
        }
        if [.began, .changed, .ended].contains(gesture.state) {
            if gesture.state == .ended, let hold = panSwipeHold, oppositeSwipe {
                panSwipeHold = nil; panSwipeTarget = nil; panSwipeArmed = false
                hold.finish(displacement: Double(p.x), fingerVelocity: Double(gesture.velocity(in: window).x), cancel: false)
                if held.live(in: presenter) != nil { presenter.panRelease(held.id, 0, 0) }
                return
            }
            let dx = p.x - origin.x, dy = p.y - origin.y
            if gesture.state != .ended { layoutPanOrigin = p }
            if dx != 0 || dy != 0 { presenter.pan(id, Double(dx), Double(dy)) }
        }
        // UIKit measures the release (LLP 1057.001 §3).
        if gesture.state == .ended {
            let hold = panSwipeHold; panSwipeHold = nil; panSwipeTarget = nil; panSwipeArmed = false
            hold?.finish(displacement: 0, fingerVelocity: 0, cancel: true)
            let v = gesture.velocity(in: port)
            if held.live(in: presenter) != nil { presenter.panRelease(held.id, Double(v.x), Double(v.y)) }
        } else if [.cancelled, .failed].contains(gesture.state) {
            let hold = panSwipeHold; panSwipeHold = nil; panSwipeTarget = nil; panSwipeArmed = false
            hold?.cancel()
            // UIKit took the contact (a system gesture, a scroll view's pan):
            // the journal says so, as the web's does (files diary F10).
            contactPan?.cancelPointer()
            if gesture.state == .cancelled { presenter.session?.log("pan cancelled: UIKit took the contact (a system gesture or a scroll view's pan)") }
            if held.live(in: presenter) != nil { presenter.panRelease(held.id, 0, 0) }
        }
    }
}
#endif
