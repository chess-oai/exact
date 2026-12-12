#if os(iOS) || os(tvOS)
import UIKit

/// @ref LLP 1057 §10.6 — the iOS carrier's one held contact (LLP 1035.003 D1).
/// UIKit synthesizes no touch (LLP 1008 §9), so the contact is `recognized`.
/// On a `pan` node its deltas take the presenter's pan path, as
/// `ContactLayoutPan`'s do, and `up` releases at the engine's tracker over the
/// synthesized samples, spaced `ms / steps` apart on the contact's own clock,
/// never the wall time between requests (LLP 1057.001 §3). Anywhere else it is
/// a finger held where it went down: its `pointerdown`, `pointermove`s and
/// `pointerup` as a real touch's, and on `up` the press a finger lifted there
/// makes, still on its target; the driver seeks the clock through a hold.
struct AgentPan {
    /// The `pan` node; nil for a finger (`pressing`), which presses on its lift.
    var node: HeldNode?
    var pressing = false
    var pointer: HeldNode?
    /// The nodes its `pointerdown` went to, which hear its `pointerup`.
    var path: [HeldNode] = []
    /// What a pressing contact's lift presses, taken where it went down.
    var reach: FingerReach?
    /// The node a finger shows pressed while it is held (`NodeView.pressed`:
    /// its `-exact-press-scale`, else the platform's dim), as a touch's
    /// `touchesBegan` sets it.
    var shown: HeldNode?
    var feedback: RecognizedPress?
    /// The contact in the viewport's space, and its synthetic time in seconds.
    var at: CGPoint
    var t: Double
    var began = false
    /// The modifiers held through it, a chord prefix (`KeyCodes.held`).
    var held = ""
}

/// What a finger reaches where it lands, as `touchesEnded` resolves it
/// (`AgentAddressedTap.swift`): the node it is in, and in it an SVG element,
/// an inline run with its own press, a Markdown run's link, or the node its
/// press goes to. Taken before the pointer events, it is what the lift
/// presses, whatever they do to the tree (a real contact keeps its target).
struct FingerReach {
    var reached: HeldNode?
    var element: UInt32?
    var run: UInt32?
    var href: String?
    var action: HeldNode?
    var path: PressPath?
    var lifetime: PressPath?
    var layoutHit: LayoutHit?
    /// With no press target: the path to the invoker the lift activates.
    var invocation: PressPath?
    /// A native control in the reached node took the touch (`controlTakesTouch`).
    var consumed = false
    /// The finger landed in UIKit's views of a controller the reached node hosts (`NodeView.landing(_:)`).
    var inHostedController = false
    var presentationsOpen: Bool { path?.presentationsOpen ?? true }

    /// A touch's contact begins in `touchesBegan`, after `PointerRecognizer`
    /// has sent `pointerdown`: what that handler did and undid cancels an
    /// in-page press for nothing, and what it left disabled cancels it for
    /// good. A crossing press the recognizer found dead before then stays
    /// cancelled. The press keeps the target it reached.
    mutating func rearm(_ presenter: Presenter) {
        guard let node = reached?.live(in: presenter) else { return }
        if let old = path, old.bubbled, !old.isLive(in: presenter) { return }
        let fresh = PressPath(from: node, presenter: presenter, trackOpenings: false)
        guard fresh.isLive(in: presenter) else { return }
        lifetime = fresh
        if path != nil, let action = action?.live(in: presenter) { path = PressPath(from: node, to: action, presenter: presenter) }
        if invocation != nil, let invoker = presenter.menus.invoker(from: node) { invocation = PressPath(from: node, to: invoker, presenter: presenter) }
    }
}

extension Agent {
    /// What a held contact on `view` would reach.
    enum HeldReach {
        /// A `pan` node, whose recognized pan the contact delivers.
        case pan(NodeView)
        /// A swipe or a drag binding UIKit would offer the touch, which no
        /// recognized contact reaches: only UIKit's arbitration could give it
        /// the contact or withhold it, so a finger held here could not move
        /// what a real one would.
        case contested
        /// No drag: a finger, its pointer events and its lift's press.
        case finger
    }

    /// What a contact on `view` (the view hit where it lands, at window x
    /// `x`) would reach, offered the touch as UIKit offers it
    /// (`gestureRecognizer(_:shouldReceive:)` and `gestureRecognizerShouldBegin`):
    /// from the view up, a press below a node keeps its swipe and drag
    /// bindings from the touch (rule 3) though a `pan` passes it, a scroll view
    /// below keeps its height and transform bindings, a field or a text area
    /// keeps every drag above it, and a swipe begins only from past the screen
    /// edge in a direction its `touch-action` does not leave to the platform
    /// (rightward, or leftward to close a row already open). The innermost
    /// `pan` still offered the touch is its node's unless a swipe or a binding
    /// below it, or on it, is offered too (`contested`); with no pan, an
    /// offered swipe or binding is `contested` and nothing is a finger.
    static func heldReach(from view: UIView, x: CGFloat) -> HeldReach {
        var at: UIView? = view
        var pressBelow = false, scrollBelow = false, offered = false
        while let current = at {
            if let node = current as? NodeView {
                if !pressBelow {
                    let bound = node.reorderPan != nil || (!scrollBelow && (node.transformRecognizer != nil || node.heightRecognizer != nil))
                    let swipe = node.swipeRecognizer != nil && !node.disabled && Double(x) >= Gesture.edge
                        && (!node.allowsTouchPan(CGPoint(x: 1, y: 0)) || (node.translate.x > 0.5 && !node.allowsTouchPan(CGPoint(x: -1, y: 0))))
                    if bound || swipe { offered = true }
                }
                if node.handlers.contains("pan"), SwipeInput.allows(node) { return offered ? .contested : .pan(node) }
                if node.field != nil || node.textArea != nil { break }
                if node.handlers.contains("press") { pressBelow = true }
            }
            if current is UIScrollView { scrollBelow = true }
            at = current.superview
        }
        return offered ? .contested : .finger
    }

    /// Whether `node` is hidden from pointer delivery. Ordinary hits exclude any hidden view or ancestor;
    /// native projections (`projected: true`) hide their authored container (`hostHidden`) while UIKit draws
    /// the control, so only detachment or author hiding (`display: none`, `fixedHidden`, disclosure) excludes them.
    private static func isPointerHidden(_ node: NodeView, projected: Bool) -> Bool {
        guard projected else { return node.isHiddenOrHiddenAncestor }
        return node.window == nil || enclosing(node).contains(where: \.hiddenByAuthor)
    }

    /// The pointer observer is independent of the pan recognizer, as for a
    /// real touch. Its nearest enabled owner may be a child of the pan node.
    private static func pointerNode(from view: UIView, projected: Bool = false) -> NodeView? {
        var current: UIView? = view
        var crossed = false
        while let v = current {
            if let n = v as? NodeView, !n.disabled, !(crossed ? n.authoredInert : n.inert),
               !isPointerHidden(n, projected: projected),
               !n.handlers.isDisjoint(with: ["pointerdown", "pointermove", "pointerup", "pointercancel"]) { return n }
            // Through a `portal` mover's declaration, and a sheet's or a lifted popover's authored parents, as `MountRelay`
            let presenter = (v as? NodeView)?.presenter
            let next = presenter?.declaredParent(of: v) ?? presenter?.listenerParent(of: v) ?? v.superview
            if presenter?.crossesPresentation(from: v, to: next) == true { crossed = true }
            current = next
        }
        return nil
    }

    /// The nodes a finger on `view` sends its `pointerdown` and `pointerup`
    /// to, as `PointerRecognizer` resolves a real touch's: from the innermost
    /// enabled node hearing the pointer up, each that hears either.
    static func fingerPath(from view: UIView, projected: Bool = false) -> [HeldNode] {
        #if os(iOS)
        return (pointerNode(from: view, projected: projected).map(PointerRecognizer.bubbling(from:)) ?? []).map(HeldNode.init)
        #else
        return [] // tvOS touches no node (PointerIOS.swift)
        #endif
    }

    /// The `pinch` or `pinchrelease` binding a pair of fingers about `point` (in `window`) reports to, as
    /// `ReportingPinch` receives a real pair: the fingers start 40 points to either side, where the real pinch
    /// puts them (`realPinch`, `touches.mjs`), and the binding is this session's innermost enabled one that
    /// holds both, neither through a control. Nil where none hears that pair.
    func reportingPinchBinding(about point: CGPoint, in window: UIWindow) -> NodeView? {
        #if os(iOS)
        let fingers = ([-40, 40] as [CGFloat]).compactMap { window.hitTest(CGPoint(x: point.x + $0, y: point.y), with: nil) }
        guard fingers.count == 2 else { return nil }
        return Agent.enclosing(fingers[0]).first { node in
            node.extras?.reportingPinch != nil && presenter.views[node.id] === node && SwipeInput.allows(node)
                && fingers.allSatisfy { $0.isDescendant(of: node) && ReportingPinch.allowsHit($0, on: node, in: presenter) }
        }
        #else
        return nil // tvOS touches no node (PointerIOS.swift)
        #endif
    }

    /// The agent's `tap … pinch <scale>` to `binding` (LLP 1057.001 §4.1, §5): the spread in eight moves, then
    /// its one release, about `point` (a window point). Each is sent to the node as it then stands: nothing more
    /// once it is gone or its view is another node's, and once it is disabled the release at scale 1 that a
    /// cancelled pair ends on, as `ReportingPinch` sends it.
    func reportRecognizedPinch(_ binding: NodeView, scale: Double, about point: CGPoint) {
        #if os(iOS)
        let held = HeldNode(binding)
        for step in 1...9 {
            guard let node = held.live(in: presenter) else { return }
            let at = presenter.client(point), x = Double(at.x), y = Double(at.y)
            guard SwipeInput.allows(node) else {
                if step > 1 { presenter.pinch(node, ended: true, scale: 1, x: x, y: y, cancelled: true) }
                return
            }
            // From the eighth move on, the scale itself, which `1 + (scale - 1)` rounds away when it is tiny.
            presenter.pinch(node, ended: step == 9, scale: step < 8 ? 1 + (scale - 1) * (Double(step) / 8) : scale, x: x, y: y)
        }
        #endif
    }

    /// Native projections activate without traversing the ordinary press path.
    /// Their pointer observers still hear the contact before the control acts.
    func nativePointer(_ node: NodeView, request: [String: Any], at point: CGPoint? = nil) -> Bool {
        let snapshot = HeldNode(node)
        let positioned = ["at", "x", "y"].contains { request[$0] != nil }
        // A finger lands only at a point the activation drew, given here or found
        // below: a tab in More's list or an unrevealed swipe action has none.
        var lands = point != nil
        var point = point
        if positioned || point == nil {
            // The tap already checked coverage. Waiting for UIKit again here
            // can deliver another event before pointerdown.
            var frame: CGRect?
            if let (control, segment) = presenter.segments.drawn(node) { frame = box(control, region: segment) }
            else if case .success(let item)? = barItem(node) { frame = box(item.bar, region: item.item) }
            else if case .success(let tab)? = tabItem(node) { frame = box(tab) }
            lands = lands || frame != nil
            point = tapPoint(request, node: node, drawn: frame).map(windowPoint)
        }
        let at = point ?? windowPoint(.zero), held = Agent.heldPrefix(request)
        if lands { passingDown(at: at) }
        let path = Agent.fingerPath(from: node, projected: true) // after a handle's down, as `touchesBegan` resolves it
        fingerPointer(.down, path, at: at, held: held, projected: true)
        fingerPointer(.up, path, at: at, held: held, projected: true)
        return snapshot.live(in: presenter) != nil && !node.disabled && !node.inert && node.window != nil
    }

    /// A request's `modifiers` (`Shift+Meta`) as a chord prefix (`Shift+Meta+`).
    static func heldPrefix(_ req: [String: Any]) -> String {
        (req["modifiers"] as? String).map { $0.isEmpty || $0.hasSuffix("+") ? $0 : $0 + "+" } ?? ""
    }

    /// A viewport point (`box`'s space) in the window.
    func windowPoint(_ at: CGPoint) -> CGPoint {
        let vp = presenter.viewport
        return vp.convert(CGPoint(x: at.x + vp.pageOrigin.x, y: at.y + vp.pageOrigin.y), to: nil)
    }

    /// A finger's `pointerdown` or `pointerup` at `window` (a window point)
    /// to `path`, innermost first, as `PointerRecognizer` sends a real
    /// touch's: the down to each node still the tree's, enabled and hearing
    /// it, the up to each still the tree's (one its down disabled hears its
    /// release too), until a handler stops it; `held`, the modifiers.
    func fingerPointer(_ kind: PointerKind, _ path: [HeldNode], at window: CGPoint, held: String = "", projected: Bool = false) {
        let name = kind == .down ? "pointerdown" : kind == .cancel ? "pointercancel" : "pointerup"
        guard path.contains(where: { $0.live(in: presenter)?.handlers.contains(name) == true }) else { return }
        presenter.propagating {
            // Each resolved at its turn: a handler further in may have
            // removed a node, or the pool given its view to another.
            for snapshot in path {
                guard let n = snapshot.live(in: presenter), n.handlers.contains(name),
                      !Agent.isPointerHidden(n, projected: projected),
                      kind == .up || kind == .cancel || !n.disabled else { continue }
                if kind == .down || kind == .up {
                    let bubbled = snapshot.node !== path.first?.node
                    if bubbled ? n.authoredInert : n.inert { continue }
                }
                presenter.pointer(n.id, kind, fingerSample(kind, n, at: window, held: held))
                if presenter.propagationStopped { break }
            }
        }
    }

    /// The `pointerdown` a finger landing at `window` (a window point) sends
    /// each passing handle it begins in, as `passingReceive` sends a real
    /// touch's: before the hit view's, without the modifiers, and in a
    /// dispatch of its own, so stopping one does not stop the other. Each
    /// handle is asked again at its turn: an earlier one's handler may have
    /// hidden or covered it. Returns whether any heard it.
    @discardableResult
    func passingDown(at window: CGPoint) -> Bool {
        var heard = false
        #if os(iOS)
        for snapshot in presenter.passingHandles(at: window, in: presenter.viewport.window).map(HeldNode.init) {
            guard let handle = snapshot.live(in: presenter), handle.hearsPassingDown, handle.passingTakes(at: window) else { continue }
            heard = true
            presenter.propagating { presenter.pointer(handle.id, .down, fingerSample(.down, handle, at: window, held: "")) }
        }
        #endif
        return heard
    }

    private func fingerSample(_ kind: PointerKind, _ node: NodeView, at window: CGPoint, held: String) -> PointerSample {
        let local = node.convert(window, from: nil), box = node.contentBox(), client = presenter.client(window)
        return PointerSample(x: Double(local.x - box.minX), y: Double(local.y - box.minY),
            buttons: kind == .up || kind == .cancel ? 0 : 1, pressure: kind == .up || kind == .cancel ? 0 : 0.5, type: "touch", id: 2,
            clientX: Double(client.x), clientY: Double(client.y), held: held, button: kind == .move || kind == .cancel ? -1 : 0)
    }

    private func panPointer(_ contact: AgentPan, _ kind: PointerKind) {
        let window = windowPoint(contact.at)
        if kind != .move { fingerPointer(kind, contact.path, at: window, held: contact.held); return }
        guard let node = contact.pointer?.live(in: presenter), !node.isHiddenOrHiddenAncestor, !node.inert,
              node.handlers.contains("pointermove") else { return }
        presenter.pointer(node.id, .move, fingerSample(.move, node, at: window, held: contact.held))
    }

    /// A hold's time on the platform's clock: none under the agent's
    /// (`virtual`: the driver seeks the runner by it), else the main run
    /// loop turns for it, as AppKit's carrier does, so UIKit's own motion
    /// runs on. No UIKit recognizer sees the recognized contact either way.
    func holdTime(_ ms: Double, _ req: [String: Any]) {
        if ms > 0, ms.isFinite, req["virtual"] as? Bool != true { RunLoop.main.run(until: Date(timeIntervalSinceNow: ms / 1000)) }
    }

    /// What a finger at `p` (a window point) on `hit` reaches, taken now.
    func fingerReach(_ hit: UIView, at p: CGPoint) -> FingerReach {
        let landing = NodeView.landing(hit)
        guard let node = landing.node else { return FingerReach() }
        let local = node.local(p)
        let element = node.kind == "svg" && !node.inert ? presenter.svg?.target(node.id, at: local) : nil
        let run = element == nil && !node.disabled && !node.inert ? node.inlineActivationTarget(at: local) : nil
        let href = element == nil && run == nil && node.inlineActivationTarget(at: local) == nil ? node.inlineLink(at: local) : nil
        let action = element == nil ? node.activationTarget(at: p) : nil
        var reach = FingerReach(reached: HeldNode(node), element: element, run: run?.id, href: href, action: action.map(HeldNode.init))
        reach.layoutHit = LayoutHits.touched(hit, at: p)
        reach.lifetime = PressPath(from: node, presenter: presenter, trackOpenings: false)
        reach.consumed = node.controlTakesTouch(at: p)
        reach.inHostedController = landing.inHostedController
        // An inline run or link takes the touch first: no press crosses then.
        if run == nil, href == nil, let action {
            reach.path = PressPath(from: node, to: action, presenter: presenter)
        } else if element == nil, run == nil, href == nil, !reach.consumed, let invoker = presenter.menus.invoker(from: node) {
            // As a real touch's contacts up to the invoker, cancelled for good.
            reach.invocation = PressPath(from: node, to: invoker, presenter: presenter)
        }
        return reach
    }

    /// `lift` checks every captured path before focus. After focus, an in-page
    /// press walks its live ancestry so its own focus may reparent the target
    /// (`touchesEnded`'s `movedByFocus`); a crossing still checks its captured path.
    func stillPresses(_ reach: FingerReach) -> NodeView? {
        guard let target = reach.action?.live(in: presenter) else { return nil }
        if let path = reach.path, path.bubbled {
            return path.isLive(in: presenter) && target.takesPress(bubbled: true) ? target : nil
        }
        guard let node = reach.reached?.live(in: presenter), !node.inert else { return nil }
        var v: UIView? = node
        while let cur = v {
            if let n = cur as? NodeView, n.disabled || n.authoredInert { return nil }
            if cur === target { return target.takesPress(bubbled: presenter.pressBox(of: target, from: node) !== target) ? target : nil }
            v = presenter.listenerParent(of: cur) ?? cur.superview
        }
        return nil
    }

    /// Click count and device for an agent tap: touch on iOS; neutral on tvOS
    /// and where the agent paints what UIKit presses with no touch: a row of
    /// a substitute menu, a pull-down opener, a header button the bar shows.
    func agentPressInput(for node: NodeView, pressing target: NodeView? = nil) -> PressInput {
        #if os(iOS)
        presenter.menus.usesPlatformMenuPress(node, pressing: target) || presenter.navigation.standsForBarItem(target ?? node)
            ? .neutral : PressInput(detail: 1, pointerType: "touch")
        #else
        .neutral
        #endif
    }

    /// What a finger's lift at `p` does once its pointer events are sent,
    /// against what it reached where it landed (`reach`), never a fresh hit
    /// test: a run's or a link's activation, else the press's focus
    /// (`NodeView.touchesEnded`, up the responder chain: the nearest node
    /// that takes the focus takes it — an input's field, a node with a
    /// focus/blur/key handler — and whatever had it lets go), then the press.
    func lift(_ reach: FingerReach, at p: CGPoint, held: String) -> [String: Any] {
        // As `touchesEnded`: a node the events took away, gave to another
        // node (`NodePool.rebind`) or disabled ends the touch there, with no
        // activation, no press and no focus change.
        guard reach.layoutHit?.isLive ?? true, reach.lifetime?.isLive(in: presenter) ?? true, reach.presentationsOpen, reach.path?.isLive(in: presenter) ?? true, reach.invocation?.isLive(in: presenter) ?? true,
              let node = reach.reached?.live(in: presenter), !node.disabled else { return ["pressed": NSNull()] }
        if let run = reach.run, !node.inert, node.activateInline(run, at: p, input: agentPressInput(for: node)) { return ["pressed": Int(run)] }
        if let href = reach.href {
            if node.pressReaderAtom(href) { return ["pressed": Int(node.id)] } // an inline atom (LLP 1045.000 D7)
            presenter.session?.follow(href)
            return ["followed": href]
        }
        if reach.element == nil, reach.run == nil, !reach.consumed, reach.invocation == nil,
           let row = presenter.groupedLists?.selectRadioRow(from: node, pressing: reach.action?.live(in: presenter)) {
            return ["pressed": Int(row), "delivery": "host-activation", "native": "grouped-list"]
        }
        var handoff: PressHandoff?
        defer { handoff?.dispatched() }
        // As `touchesEnded`: a finger that presses nothing in UIKit's views of a controller the node hosts leaves the focus
        if reach.action != nil || !reach.inHostedController {
            if let field = (node.textArea as UIView?) ?? node.field {
                // A pill's press, as its tap recognizer takes a finger's (FieldAtoms.swift, LLP 1045.000 D7).
                if let area = field as? TextArea, let hit = area.atom(at: area.convert(p, from: nil)) {
                    guard area.pressAtom(hit.range) else { return ["pressed": NSNull()] }
                    return ["pressed": Int(node.id), "atom": hit.atom.kind]
                }
                handoff = presenter.beginPress(control: field)
                if !field.isFirstResponder { _ = field.becomeFirstResponder() }
            } else {
                // The node settles the press's focus as a finger's does
                handoff = node.focusForPress(target: reach.action?.live(in: presenter))
            }
        }
        guard reach.layoutHit?.isLive ?? true, reach.lifetime?.survivesFocus(in: presenter) ?? true else { return ["pressed": NSNull()] }
        // The press, its target checked after the focus's callbacks too.
        var pressed: Any = NSNull()
        if let element = reach.element, let node = reach.reached?.live(in: presenter), !node.disabled, !node.inert { node.activateSvg(element, held: held, input: agentPressInput(for: node)); pressed = Int(element) }
        if reach.element == nil, reach.presentationsOpen, reach.reached?.live(in: presenter) === node {
            let target = stillPresses(reach)
            if target != nil || reach.action == nil && reach.invocation?.isLive(in: presenter) == true {
                presenter.menus.activating(from: node, pressing: target, consumed: reach.consumed) {
                    if let target {
                        presenter.press(target.id, held: held, at: p, input: agentPressInput(for: node, pressing: target), bubbled: reach.path?.bubbled == true || presenter.pressBox(of: target, from: node) !== target)
                        pressed = Int(target.id)
                    }
                }
            }
        }
        return ["pressed": pressed]
    }

    /// `tap <scroller> drag <dx> <dy>` without real touches (LLP 1116.003; r5
    /// weather, mood journal): the content follows the finger over `ms`
    /// milliseconds — up 300 points for a drag of -300 — within its range.
    /// The lift leaves no fling and settles the bars (`rest`). A pull far
    /// enough past the top starts pull to refresh (`refreshed`). Only on a
    /// node that scrolls itself (a scroll container, a grouped list), where
    /// the scroll view's pan is what takes the drag; a finger there must
    /// land on it. A drag on anything else reaches whatever UIKit's
    /// arbitration gives it, which only a real touch tests: refused, naming
    /// `--touch platform`.
    func scrollDrag(_ req: [String: Any]) -> [String: Any] {
        let flat = flatBoxForRequest(req)
        guard let v = view(req) ?? flat?.host, let win = v.window else { return miss(req) }
        guard let delta = req["scrollDrag"] as? [Double], delta.count == 2, delta.allSatisfy(\.isFinite) else { return ["error": "drag: dx and dy must be finite"] }
        let ms = (req["ms"] as? Double) ?? 0
        guard ms.isFinite, ms >= 0, ms <= 2000 else { return ["error": "drag: duration must be 0–2000 ms"] }
        if flat == nil, v.scrollDormant { v.needScroll() }
        let list = presenter.groupedLists?.scroller(for: v.id).flatMap { $0.superview === v ? $0 : nil }
        guard flat == nil, let sv = list ?? v.scroll, sv.isScrollEnabled else {
            return ["error": "drag #\(flat?.id ?? v.id) starts on nothing the agent scrolls, so it is a gesture only a real touch makes (a row's swipe actions, a slider, a pan): drive with --touch platform (LLP 1080.000 §11), which a test's `tap … drag` already is. Without it a drag scrolls only a scroll or list it starts on (`tap <scroll or list> drag 0 -300`), and `tap <action>` performs a row's swipe action"]
        }
        // Where the finger goes down: the request's point in the viewport, else the middle.
        let b = box(v), vp = presenter.viewport
        let start = (req["from"] as? [Double]).map { CGPoint(x: $0[0], y: $0[1]) } ?? CGPoint(x: b.midX, y: b.midY)
        let p = vp.convert(CGPoint(x: start.x + vp.pageOrigin.x, y: start.y + vp.pageOrigin.y), to: nil)
        if let why = offscreen(v, box: CGRect(origin: start, size: .zero), hit: win.hitTest(p, with: nil)) { return ["error": "drag #\(v.id): \(why)"] }
        if let hit = win.hitTest(p, with: nil), let why = obscured(v, at: p, hit: hit) { return ["error": "drag #\(v.id) at (\(Agent.r2(start.x)), \(Agent.r2(start.y))): \(why)"] }
        MainActor.assumeIsolated { HeldState.input(at: win.hitTest(p, with: nil)) } // the finger's accepted down: real input, which lets a held state go
        let scrollsX = (sv as? ScrollView)?.scrollsX ?? false, scrollsY = (sv as? ScrollView)?.scrollsY ?? true
        let o = sv.contentOffset
        // Match UIKit's pan admission: no pan begins when the drag lies mostly along an axis the
        // scroll view hides or has no range on, or where touch-action / input ownership refuses it.
        let move = CGPoint(x: CGFloat(delta[0]), y: CGFloat(delta[1]))
        let admitted: Bool = {
            guard move != .zero else { return true }
            let horizontal = abs(move.x) > abs(move.y)
            if let scroll = sv as? ScrollView,
               !scroll.admitsPan(velocity: .zero, translation: move, start: scroll.convert(p, from: nil), chain: false) {
                return false
            }
            guard horizontal ? scrollsX : scrollsY else { return false }
            let i = sv.adjustedContentInset
            let range = horizontal
                ? sv.contentSize.width + i.left + i.right - sv.bounds.width
                : sv.contentSize.height + i.top + i.bottom - sv.bounds.height
            #if os(iOS)
            let hasRefresh = sv.refreshControl != nil
            #else
            let hasRefresh = false
            #endif
            return range > 0.5 || (horizontal ? sv.alwaysBounceHorizontal : (sv.alwaysBounceVertical || hasRefresh))
        }()
        if !admitted {
            return ["tapped": Int(v.id), "at": [Agent.r2(start.x), Agent.r2(start.y)], "scrolledBy": [0.0, 0.0],
                    "delivery": "recognized", "native": "scroll", "refreshed": false]
        }
        // A drag ends a smooth correction, as a wheel does (LLP 1070.000 §11).
        if let owner = sv.superview as? NodeView, presenter.collections.animating.contains(owner.id) { presenter.collections.animationEnded(owner.id, dragging: true) }
        let held = HeldNode(v), generation = session.generation
        // Recognized scrolling has no UIKit touch to hold its end at a bound.
        let end = v.scrollEnd ?? ScrollEnd()
        v.scrollEnd = end
        end.live = true
        end.hold()
        let began = CACurrentMediaTime(), duration = ms / 1000
        var cancelled = false
        while duration > 0, delta[0] != 0 || delta[1] != 0 {
            guard session.state != .destroyed, session.generation == generation, held.live(in: presenter) === v,
                  v.window === win, sv.window === win, sv.isScrollEnabled, list != nil ? list?.superview === v : v.scroll === sv else {
                cancelled = true
                break
            }
            let elapsed = CACurrentMediaTime() - began
            if elapsed >= duration { break }
            let progress = CGFloat(elapsed / duration)
            Agent.place(sv, at: CGPoint(x: o.x - CGFloat(delta[0]) * progress, y: o.y - CGFloat(delta[1]) * progress), x: scrollsX, y: scrollsY)
            // Let UIKit commit frames and service observations between samples. Use elapsed time so a delayed turn
            // does not lengthen the gesture; title snapping belongs only to the lift.
            RunLoop.main.run(until: Date(timeIntervalSinceNow: min(1 / 60, max(0, duration - (CACurrentMediaTime() - began)))))
        }
        if !cancelled {
            Agent.rest(sv, at: CGPoint(x: o.x - CGFloat(delta[0]), y: o.y - CGFloat(delta[1])), x: scrollsX, y: scrollsY)
        }
        let by = sv.contentOffset
        // A finger's drag shows the indicators, which fade once it lifts; an
        // offset written directly shows none.
        if !cancelled, by != o { sv.flashScrollIndicators() }
        // A finger pulled far enough past the top starts the refresh
        // control as it lifts. Measured with real touches (iOS 27
        // simulator, Shelf's discover list): 200 points past the top
        // refreshes, 180 does not.
        var refreshed = false
        #if os(iOS)
        let pull = CGFloat(delta[1]) - (o.y + sv.adjustedContentInset.top)
        if !cancelled, scrollsY, pull >= 200, let control = sv.refreshControl, control.isEnabled, !control.isRefreshing {
            control.beginRefreshing()
            control.sendActions(for: .valueChanged)
            refreshed = true
        }
        #endif
        if v.incarnation == held.incarnation, v.scrollEnd === end {
            end.live = false
            if session.state != .destroyed, session.generation == generation, held.live(in: presenter) === v, v.scrollView === sv {
                v.scrollMayHaveEnded(sv)
            }
        }
        session.timerAdmissions.check()
        if !cancelled { presenter.settlePump() }
        var reply: [String: Any] = ["tapped": Int(held.id), "at": [Agent.r2(start.x), Agent.r2(start.y)], "scrolledBy": [Agent.r2(by.x - o.x), Agent.r2(by.y - o.y)],
                                   "delivery": "recognized", "native": "scroll", "refreshed": refreshed]
        if cancelled { reply["cancelled"] = true }
        return reply
    }

    /// Leaves `sv` where a person's scroll to `want` leaves it, on the axes
    /// `x` and `y`: at its authored snap, or under a large title, at one of the
    /// title's two rests. Without a snap area, a person's scroll does not stop with the content
    /// partway under a large title: as the finger lifts, UIKit eases it to the
    /// title's open rest or its closed one, whichever is nearer (iOS 27, a
    /// 52-point title alone in its bar: 23 and 25 points in went back open, 28
    /// and 31 closed). The rests are found by moving just past the top and
    /// half a window down, laid out: no view the window shows goes as far as
    /// the 1.25 windows at which a native module's view is released
    /// (`HeavyLeaves.hideFar`). A bar with a search field, whose rests were
    /// not measured, is left as `place` leaves it.
    static func rest(_ sv: UIScrollView, at want: CGPoint, x: Bool, y: Bool) {
        let node = sv.superview as? NodeView
        let snap = node?.snapTarget(want, in: sv)
        place(sv, at: snap ?? want, x: x, y: y)
        if snap != nil && ScrollSnap.Kind(node?.style["scroll_snap_type"]?.string)?.y == true { return }
        // tvOS has no large titles.
        #if os(iOS)
        let o = sv.contentOffset, top = -sv.adjustedContentInset.top, reach = min(sv.bounds.height, sv.window?.bounds.height ?? 0) / 2
        guard y, o.y > top + 0.5, o.y < top + reach, let c = bar(following: sv), c.navigationItem.searchController == nil,
              c.navigationController?.navigationBar.prefersLargeTitles == true, c.navigationItem.largeTitleDisplayMode != .never else { return }
        let move = { (to: CGFloat) -> CGFloat in
            sv.setContentOffset(CGPoint(x: o.x, y: to), animated: false)
            sv.window?.layoutIfNeeded()
            return -sv.adjustedContentInset.top
        }
        let open = move(top - 1)
        let closed = move(min(open + reach, max(open, sv.contentSize.height + sv.adjustedContentInset.bottom - sv.bounds.height)))
        let inBand = closed - open > 0.5 && o.y > open + 0.5 && o.y < closed - 0.5
        place(sv, at: CGPoint(x: o.x, y: !inBand ? o.y : o.y - open < closed - o.y ? open : closed), x: false, y: true)
        #endif
    }

    /// Leaves `sv` where a scroll with motion to `want` leaves it, on the axes
    /// `x` and `y`: the content moved by the difference, held within the
    /// range, and UIKit's bars as that scroll leaves them. UIKit moves a bar
    /// only as it lays out after an offset, and a large title the bar closes
    /// or opens takes its height off the top inset or adds it, moving the
    /// offset by as much; so the offset is set, laid out, and set again within
    /// the range the bars leave, up to four times, until it holds. The
    /// scroller a navigation bar follows is first set a point past its top
    /// when the scroll goes past it, as a pull does: that opens a large title
    /// the bar had closed, and no offset strays further from the range
    /// (measured against `setContentOffset(_:animated: true)` on iOS 27).
    /// A pull first sets the offset at the top and lays out, so the rows that
    /// come into view size themselves within the range: a size that changes
    /// while the offset is past the range makes UIKit animate the offset back
    /// by that distance, which, added after the offset is set back here,
    /// would leave the content that far below its top.
    static func place(_ sv: UIScrollView, at want: CGPoint, x: Bool, y: Bool) {
        let range = { () -> (min: CGPoint, max: CGPoint) in
            let i = sv.adjustedContentInset
            return (CGPoint(x: -i.left, y: -i.top), CGPoint(x: max(-i.left, sv.contentSize.width + i.right - sv.bounds.width), y: max(-i.top, sv.contentSize.height + i.bottom - sv.bounds.height)))
        }
        let held = { (pull: Bool) -> CGPoint in
            let r = range()
            return CGPoint(x: x ? min(max(want.x, r.min.x), r.max.x) : sv.contentOffset.x,
                           y: y ? min(max(want.y, r.min.y - (pull ? 1 : 0)), r.max.y) : sv.contentOffset.y)
        }
        let hold = { (pull: Bool) in
            sv.setContentOffset(held(pull), animated: false)
            sv.window?.layoutIfNeeded()
            for _ in 0..<4 {
                let settled = held(false)
                if abs(sv.contentOffset.x - settled.x) <= 0.5 && abs(sv.contentOffset.y - settled.y) <= 0.5 { break }
                sv.setContentOffset(settled, animated: false)
                sv.window?.layoutIfNeeded()
            }
        }
        let pull = y && want.y < range().min.y && bar(following: sv) != nil
        if pull { hold(false) }
        hold(pull)
    }

    /// The view controller whose navigation bar follows `sv`'s offset at its top edge (UIKit's `contentScrollView(for: .top)`)
    static func bar(following sv: UIScrollView) -> UIViewController? {
        var at: UIResponder? = sv
        while let cur = at {
            if let c = cur as? UIViewController, c.contentScrollView(for: .top) === sv { return c }
            at = cur.next
        }
        return nil
    }

    /// The phase's reply, or nil where no pan contact applies (`unsupported`).
    func recognizedPan(_ phase: String, _ req: [String: Any]) -> [String: Any]? {
        let point = { (p: CGPoint) in [Agent.r2(p.x), Agent.r2(p.y)] }
        if phase == "down" {
            guard panContact == nil else { return ["error": "a contact is already down; use `tap up` or `tap cancel` first"] }
            let flat = flatBoxForRequest(req)
            guard let v = view(req) ?? flat?.host, let win = v.window else { return nil }
            let b = flat.map { box($0.host.container, region: $0.rect) } ?? box(v)
            let at = CGPoint(x: (req["x"] as? Double) ?? b.midX, y: (req["y"] as? Double) ?? b.midY)
            guard at.x.isFinite, at.y.isFinite else { return ["error": "tap down: the point must be finite"] }
            let t = CACurrentMediaTime()
            // Offered as UIKit offers the touch: from the view hit where it
            // lands (a button inside the named row), when that is in the target.
            let p = windowPoint(at), seen = win.hitTest(p, with: nil)
            let hit = seen.flatMap { $0 === v || $0.isDescendant(of: v) ? $0 : nil } ?? v
            // A passing handle the touch begins in is offered it too, from the window (PassingHandleIOS.swift).
            let reach = presenter.passingHandles(at: p, in: win).isEmpty ? Agent.heldReach(from: hit, x: p.x) : .contested
            guard case .pan(let node) = reach else {
                // A drag's contact (`pan`) is a pan's or none: a finger held elsewhere moves nothing.
                if req["pan"] != nil { return nil }
                if case .contested = reach {
                    return ["phase": phase, "delivery": "unsupported",
                            "reason": "a swipe or drag binding UIKit would offer this touch; only UIKit's arbitration could give it the contact, and no recognizer sees a recognized one (LLP 1035.003 D1)"]
                }
                // A finger held still: it lands only where the target is seen, as a tap's does.
                if let why = offscreen(v, box: CGRect(origin: at, size: .zero), hit: seen)
                    ?? seen.flatMap({ hit in obscured(v, at: p, hit: hit) ?? flat.flatMap { flatObscured($0, at: p, hit: hit) } }) {
                    return ["error": "tap #\(v.id) down: \(why)"]
                }
                let touched = seen ?? v
                MainActor.assumeIsolated { HeldState.input(at: touched) } // a finger on a held node lets its hold go (HeldState.swift)
                var contact = AgentPan(node: nil, pressing: true, pointer: Agent.pointerNode(from: touched).map(HeldNode.init), path: Agent.fingerPath(from: touched),
                                       reach: fingerReach(touched, at: p), at: at, t: t, held: Agent.heldPrefix(req))
                panPointer(contact, .down)
                if presenter.navigation.holdsAgentTargets { contact.reach = nil }
                else { contact.reach?.rearm(presenter) }
                if let reach = contact.reach, reach.layoutHit?.isLive ?? true, reach.element == nil, reach.run == nil, reach.href == nil,
                   let target = reach.action?.live(in: presenter), !target.disabled, !target.inert,
                   target.handlers.contains("press") || target.defaultLink != nil || target.isNativeButton && presenter.invocation(of: target) != nil {
                    target.pressed = true
                    highlight(target, true)
                    contact.shown = HeldNode(target)
                    let feedback = RecognizedPress(target)
                    reach.lifetime?.holdFeedback(feedback)
                    reach.layoutHit?.feedback = feedback
                    contact.feedback = feedback
                }
                panContact = contact
                return ["contact": Int(flat?.id ?? v.id), "phase": "down", "at": point(at), "delivery": "recognized"]
            }
            presenter.onPanSample?(true, Double(at.x), Double(at.y), t)
            // A stationary contact keeps its activation even without a press listener.
            var contact = AgentPan(node: HeldNode(node), pointer: Agent.pointerNode(from: hit).map(HeldNode.init), path: Agent.fingerPath(from: hit),
                                   reach: fingerReach(hit, at: p), at: at, t: t, held: Agent.heldPrefix(req))
            MainActor.assumeIsolated { HeldState.input(at: hit) } // where the finger lands, a held node inside the pan's included
            panContact = contact
            panPointer(contact, .down)
            if presenter.navigation.holdsAgentTargets { panContact?.reach = nil }
            else { panContact?.reach?.rearm(presenter) }
            return ["contact": Int(node.id), "phase": "down", "at": point(at), "delivery": "recognized"]
        }
        guard var contact = panContact else { return nil }
        if contact.pressing { return fingerPhase(phase, req, &contact) }
        guard let node = contact.node?.live(in: presenter), node.handlers.contains("pan"), SwipeInput.allows(node) else {
            // The node went or stopped panning: the contact is over, at rest.
            panContact = nil
            panPointer(contact, .cancel)
            if contact.began, let node = contact.node?.live(in: presenter) { presenter.panRelease(node.id, 0, 0) }
            return ["phase": phase, "contact": false, "cancelled": true, "at": point(contact.at), "delivery": "recognized"]
        }
        let ms = max(0, (req["ms"] as? Double) ?? 0)
        switch phase {
        case "move":
            let to = CGPoint(x: (req["x"] as? Double) ?? Double(contact.at.x) + ((req["dx"] as? Double) ?? 0),
                             y: (req["y"] as? Double) ?? Double(contact.at.y) + ((req["dy"] as? Double) ?? 0))
            guard to.x.isFinite, to.y.isFinite, ms.isFinite else { return ["error": "tap move: the point and duration must be finite"] }
            // Steps as the web carrier's: one per 16 ms, at least one.
            let steps = max(1, Int((ms / 16).rounded()))
            let from = contact.at
            var last = from
            for i in 1...steps {
                let f = CGFloat(i) / CGFloat(steps)
                let p = i == steps ? to : CGPoint(x: from.x + (to.x - from.x) * f, y: from.y + (to.y - from.y) * f)
                contact.t += ms / 1000 / Double(steps)
                contact.at = p
                panPointer(contact, .move)
                presenter.onPanSample?(false, Double(p.x), Double(p.y), contact.t)
                let dx = p.x - last.x, dy = p.y - last.y
                last = p
                if dx != 0 || dy != 0 { contact.began = true; presenter.pan(node.id, Double(dx), Double(dy)) }
                if contact.node?.live(in: presenter) !== node || !node.handlers.contains("pan") || !SwipeInput.allows(node) {
                    panContact = nil
                    panPointer(contact, .cancel)
                    if contact.began, let live = contact.node?.live(in: presenter) { presenter.panRelease(live.id, 0, 0) }
                    return ["phase": "move", "contact": false, "cancelled": true, "at": point(contact.at), "delivery": "recognized"]
                }
            }
            contact.at = to
            panContact = contact
            return ["phase": "move", "at": point(to), "delivery": "recognized"]
        case "hold":
            contact.t += ms.isFinite ? ms / 1000 : 0
            presenter.onPanSample?(false, Double(contact.at.x), Double(contact.at.y), contact.t)
            panContact = contact
            holdTime(ms, req)
            return ["phase": "hold", "at": point(contact.at), "delivery": "recognized"]
        case "up":
            panContact = nil
            let moving = presenter.navigation.holdsAgentTargets
            panPointer(contact, .up)
            if moving || presenter.navigation.holdsAgentTargets {
                if contact.began { presenter.panRelease(node.id, 0, 0) }
                return ["phase": "up", "cancelled": true, "at": point(contact.at), "delivery": "recognized"]
            }
            if contact.began {
                guard contact.node?.live(in: presenter) != nil else { return ["phase": "up", "delivery": "recognized"] }
                // The lift is one frame after the last move, where it lands
                // on the web and AppKit carriers too.
                contact.t += 1.0 / 60
                presenter.onPanSample?(false, Double(contact.at.x), Double(contact.at.y), contact.t)
                let (vx, vy) = presenter.panVelocity?(contact.t) ?? (0, 0)
                presenter.panRelease(node.id, vx, vy)
                return ["phase": "up", "at": point(contact.at), "delivery": "recognized", "velocity": [vx, vy]]
            }
            // A pan that never began is the press it landed on inside the
            // node, as a finger's lift, else the node's own (rule 4).
            if let reach = contact.reach {
                var reply: [String: Any] = ["phase": "up", "at": point(contact.at), "delivery": "recognized"]
                if let pressing = reach.action?.live(in: presenter) ?? reach.reached?.live(in: presenter), pressing.window != nil, box(pressing).contains(contact.at) {
                    reply.merge(lift(reach, at: windowPoint(contact.at), held: contact.held)) { _, b in b }
                }
                return reply
            }
            return ["phase": "up", "at": point(contact.at), "delivery": "recognized"]
        case "cancel":
            panContact = nil
            panPointer(contact, .cancel)
            if contact.began, contact.node?.live(in: presenter) != nil { presenter.panRelease(node.id, 0, 0) }
            return ["phase": "cancel", "at": point(contact.at), "delivery": "recognized"]
        default:
            return nil
        }
    }

    /// A native button's press is UIKit's highlight, which only
    /// `isHighlighted` draws: its node shows no dim of its own.
    private func highlight(_ node: NodeView, _ on: Bool) {
        guard node.isNativeButton, let button = presenter.controls.controls[node.id] as? UIButton else { return }
        button.isHighlighted = on
    }

    /// A finger held where it went down, off any `pan` node: a move is its
    /// `pointermove`s (nothing scrolls: `tap <scroller> drag` does), a hold
    /// moves its own time, and `up` is its `pointerup`, then the press a
    /// finger lifted there makes if it is still on its target (a lift beside
    /// it presses nothing, as a touch up outside a control does).
    private func fingerPhase(_ phase: String, _ req: [String: Any], _ contact: inout AgentPan) -> [String: Any]? {
        let point = { (p: CGPoint) in [Agent.r2(p.x), Agent.r2(p.y)] }
        let ms = max(0, (req["ms"] as? Double) ?? 0)
        switch phase {
        case "move":
            let to = CGPoint(x: (req["x"] as? Double) ?? Double(contact.at.x) + ((req["dx"] as? Double) ?? 0),
                             y: (req["y"] as? Double) ?? Double(contact.at.y) + ((req["dy"] as? Double) ?? 0))
            guard to.x.isFinite, to.y.isFinite, ms.isFinite else { return ["error": "tap move: the point and duration must be finite"] }
            let steps = max(1, Int((ms / 16).rounded())), from = contact.at
            for i in 1...steps {
                let f = CGFloat(i) / CGFloat(steps)
                contact.at = i == steps ? to : CGPoint(x: from.x + (to.x - from.x) * f, y: from.y + (to.y - from.y) * f)
                contact.t += ms / 1000 / Double(steps)
                panPointer(contact, .move)
                if let holder = contact.pointer?.live(in: presenter), holder.inert {
                    panContact = nil
                    if let node = contact.shown?.node, !node.hasPressContact { node.pressed = false; highlight(node, false) }
                    panPointer(contact, .cancel)
                    return ["phase": "move", "contact": false, "cancelled": true, "at": point(contact.at), "delivery": "recognized"]
                }
            }
            if contact.feedback?.cancelled != true, let shown = contact.shown?.live(in: presenter) {
                let inside = shown.pressInside(at: windowPoint(to))
                shown.pressFollows(inside: inside)
                highlight(shown, inside)
            }
            panContact = contact
            return ["phase": "move", "at": point(to), "delivery": "recognized"]
        case "hold":
            contact.t += ms.isFinite ? ms / 1000 : 0
            panContact = contact
            holdTime(ms, req)
            return ["phase": "hold", "at": point(contact.at), "delivery": "recognized"]
        case "up", "cancel":
            panContact = nil
            let moving = presenter.navigation.holdsAgentTargets
            // Released before the press runs, as `touchesEnded` releases it;
            // the pool reuses no pressed view, so this is still the one shown.
            if let node = contact.shown?.node, !node.hasPressContact { node.pressed = false; highlight(node, false) }
            panPointer(contact, phase == "up" ? .up : .cancel)
            var reply: [String: Any] = ["phase": phase, "at": point(contact.at), "delivery": "recognized"]
            // The press its lift makes, against what it reached where it went
            // down: a lift beside that presses nothing, as a touch up outside
            // a control does.
            guard phase == "up", !moving, !presenter.navigation.holdsAgentTargets, let reach = contact.reach,
                  let start = reach.reached?.live(in: presenter),
                  let pressing = reach.action?.live(in: presenter) ?? reach.reached?.live(in: presenter),
                  pressing.window != nil else { return reply }
            // Against a node's box as it stands unpressed (`pressInside`), as a
            // real touch's lift: its press scale makes it no smaller a target.
            let landing = presenter.pressBox(of: pressing, from: start), p = windowPoint(contact.at)
            let inside = (landing as? NodeView)?.pressInside(at: p) ?? landing.bounds.contains(landing.convert(p, from: nil))
            guard inside else { return reply }
            reply.merge(lift(reach, at: windowPoint(contact.at), held: contact.held)) { _, b in b }
            return reply
        default:
            return nil
        }
    }
}
#endif
