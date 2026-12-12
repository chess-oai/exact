// LLP 1039 D11 — iOS and iPadOS resting keyboard overlap coordinator.
// Observes local UIKit keyboard transitions, matches completion notifications to
// the active session/screen/transition target, tracks multi-session ownership
// transfers without a hide, and implements the notification-free cancelled-pan
// bounce-back fallback (2 consecutive CADisplayLink frames at pre-pan overlap
// with no running animation on the guide-constrained probe layer).
#if os(iOS)
import QuartzCore
import UIKit

package final class KeyboardGeometryCoordinatorIOS: NSObject {
    nonisolated(unsafe) package static let shared = KeyboardGeometryCoordinatorIOS()

    package enum TransitionKind: Equatable { case show, hide, changeFrame }

    private struct ActiveTransition {
        weak var session: ExactSession?
        weak var window: UIWindow?
        let generation: UInt64
        var kind: TransitionKind
        var endFrame: CGRect?
    }

    private enum PanPhase { case dragging, awaitingNextTurn, watching }

    private struct PanState {
        let token: UInt64
        weak var session: ExactSession?
        weak var window: UIWindow?
        let generation: UInt64
        let acceptedBeforePan: Double
        var phase: PanPhase
        var stableFrames: Int
        var watchDeadline: CFTimeInterval = 0
    }

    /// Hard upper bound on the post-pan cancelled-drag display link; UIKit's bounce-back completes
    /// in ~100–350 ms, so resting off baseline past this bound stops polling cleanly.
    private static let panWatchDuration: CFTimeInterval = 2.0

    private var observers: [NSObjectProtocol] = []
    private weak var ownerSession: ExactSession?
    private weak var ownerWindow: UIWindow?
    private var activeTransition: ActiveTransition?
    private var panState: PanState?
    private var nextToken: UInt64 = 0
    private var displayLink: CADisplayLink?
    private var pendingTransferToken: UInt64 = 0

    #if DEBUG
    /// Test hooks for deterministic XCTest coverage of guide readings and probe layer animations.
    package var guideOverlapOverrideForTests: ((ExactSession) -> Double?)?
    package var probeAnimatingOverrideForTests: ((ExactSession) -> Bool?)?
    package var ownerSessionOverrideForTests: ExactSession?
    package var panWatchDurationForTests: CFTimeInterval?
    package var isDisplayLinkRunningForTests: Bool { displayLink != nil }
    #endif

    private override init() { super.init() }

    /// Install the shared UIKit notification observers once.
    package func watch() {
        guard observers.isEmpty else { return }
        let c = NotificationCenter.default
        let pairs: [(Notification.Name, (KeyboardGeometryCoordinatorIOS, Notification) -> Void)] = [
            (UIResponder.keyboardWillShowNotification, { $0.handleWill(.show, notification: $1) }),
            (UIResponder.keyboardDidShowNotification, { $0.handleDid(.show, notification: $1) }),
            (UIResponder.keyboardWillHideNotification, { $0.handleWill(.hide, notification: $1) }),
            (UIResponder.keyboardDidHideNotification, { $0.handleDid(.hide, notification: $1) }),
            (UIResponder.keyboardWillChangeFrameNotification, { $0.handleWill(.changeFrame, notification: $1) }),
            (UIResponder.keyboardDidChangeFrameNotification, { $0.handleDid(.changeFrame, notification: $1) }),
            (UITextField.textDidBeginEditingNotification, { s, _ in s.syncOwner() }),
            (UITextView.textDidBeginEditingNotification, { s, _ in s.syncOwner() }),
        ]
        observers = pairs.map { name, handler in
            c.addObserver(forName: name, object: nil, queue: .main) { note in
                handler(KeyboardGeometryCoordinatorIOS.shared, note)
            }
        }
    }

    /// Synchronize which live session currently owns the keyboard. Handles multi-session transfer
    /// without a hide: departing session gets resting overlap 0, receiving session starts a new generation.
    package func syncOwner() {
        let current = findActiveEditorSession()
        if let owner = ownerSession, owner.state == .destroyed || !owner.booted || owner.view?.window == nil {
            cancelIfMatching(owner)
            ownerSession = nil
            ownerWindow = nil
        }
        guard let next = current else { return }
        let nextWindow = next.view?.window
        if next === ownerSession {
            if ownerWindow !== nextWindow {
                cancelPanFallback()
                activeTransition = nil
                ownerWindow = nextWindow
                _ = next.keyboardGeometry.transferTo(in: next)
                scheduleTransferSample(for: next)
            }
            return
        }
        let previous = ownerSession
        if let previous, previous.state != .destroyed, previous.booted {
            cancelIfMatching(previous)
            previous.keyboardGeometry.transferAway(in: previous)
        }
        ownerSession = next
        ownerWindow = nextWindow
        cancelPanFallback()
        if let cur = activeTransition, cur.window === nextWindow, cur.kind != .hide {
            let gen = next.keyboardGeometry.beginHostMotion(in: next)
            activeTransition = ActiveTransition(session: next, window: nextWindow, generation: gen, kind: cur.kind, endFrame: cur.endFrame)
        } else if previous != nil {
            activeTransition = nil
            _ = next.keyboardGeometry.transferTo(in: next)
            scheduleTransferSample(for: next)
        }
    }

    package func sessionDestroyed(_ session: ExactSession) {
        cancelIfMatching(session)
        if ownerSession === session {
            ownerSession = nil
            ownerWindow = nil
        }
    }

    package func sessionRebooted(_ session: ExactSession) {
        cancelIfMatching(session)
    }

    /// Interactive pan started on a scroll view in `window` whose mode the keys follow.
    package func panDidBegin(in window: UIWindow) {
        syncOwner()
        guard let session = sessionOwningKeys(in: window) else { return }
        cancelPanFallback()
        activeTransition = nil
        let acceptedBeforePan = session.keyboardGeometry.syntheticOverlap == nil
            ? session.keyboardGeometry.acceptedOverlap
            : session.keyboardGeometry.hostRestingOverlap
        let gen = session.keyboardGeometry.beginHostMotion(in: session)
        nextToken += 1
        panState = PanState(
            token: nextToken,
            session: session,
            window: window,
            generation: gen,
            acceptedBeforePan: acceptedBeforePan,
            phase: .dragging,
            stableFrames: 0
        )
    }

    /// Last interactive pan in `window` ended, failed, or was cancelled.
    package func panDidEnd(in window: UIWindow) {
        guard var state = panState, state.window === window, state.phase == .dragging else { return }
        guard let session = state.session,
              session.state != .destroyed, session.booted,
              session.view?.window === window,
              hasKeys(session),
              session.keyboardGeometry.generation == state.generation else {
            cancelPanFallback()
            return
        }
        state.phase = .awaitingNextTurn
        panState = state
        let token = state.token
        DispatchQueue.main.async { [weak self] in
            self?.checkPostPanNextTurn(token: token)
        }
    }

    /// Exposed to tests to drive the next-turn check synchronously when needed.
    package func checkPostPanNextTurnNow() {
        guard let state = panState, state.phase == .awaitingNextTurn else { return }
        checkPostPanNextTurn(token: state.token)
    }

    private func checkPostPanNextTurn(token: UInt64) {
        guard var state = panState, state.token == token, state.phase == .awaitingNextTurn else { return }
        guard activeTransition == nil,
              let session = state.session, let window = state.window,
              session.state != .destroyed, session.booted,
              session.view?.window === window,
              hasKeys(session),
              session.keyboardGeometry.generation == state.generation,
              !isPanning(in: window) else {
            cancelPanFallback()
            return
        }
        state.phase = .watching
        state.stableFrames = 0
        #if DEBUG
        let watchDuration = panWatchDurationForTests ?? Self.panWatchDuration
        #else
        let watchDuration = Self.panWatchDuration
        #endif
        state.watchDeadline = CACurrentMediaTime() + watchDuration
        panState = state
        startDisplayLink()
    }

    @objc private func displayLinkTick() {
        stepFallbackFrame()
    }

    /// Evaluate one display-link frame for the notification-free cancelled-pan fallback.
    /// Package-visible so XCTests can step exact frame sequences without wall-clock sleeps.
    package func stepFallbackFrame() {
        guard var state = panState, state.phase == .watching else {
            cancelPanFallback()
            return
        }
        guard activeTransition == nil,
              let session = state.session, let window = state.window,
              session.state != .destroyed, session.booted,
              session.view?.window === window,
              hasKeys(session),
              session.keyboardGeometry.generation == state.generation,
              !isPanning(in: window) else {
            cancelPanFallback()
            return
        }
        let current = readGuideOverlap(for: session, refit: false)
        let animating = isGuideProbeAnimating(for: session)
        if !animating && current == state.acceptedBeforePan {
            state.stableFrames += 1
            panState = state
            if state.stableFrames >= 2 {
                let gen = state.generation
                let baseline = state.acceptedBeforePan
                cancelPanFallback()
                // Commit baseline through D9 (last commit may be mid-drag) and restore rest silently.
                session.keyboardGeometry.recordHostRestingSample(baseline, generation: gen, silent: true, in: session)
                return
            }
        } else {
            state.stableFrames = 0
            panState = state
        }
        // Stop watching once the bound passes, after a frame that settled back has had its say
        if CACurrentMediaTime() >= state.watchDeadline { cancelPanFallback() }
    }

    package func handleWill(_ kind: TransitionKind, notification n: Notification) {
        guard isLocal(n) else { return }
        syncOwner()
        guard let session = targetSession(for: kind, notification: n),
              session.state != .destroyed, session.booted,
              matchesScreen(n, of: session),
              let window = session.view?.window else { return }
        cancelPanFallback()
        pendingTransferToken += 1
        let endFrame = n.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect
        // Companion will* notifications for the same transition (e.g. willShow + willChangeFrame
        // with the same endFrame) keep one generation and preserve show/hide polarity.
        if var cur = activeTransition,
           cur.session === session,
           cur.window === window,
           cur.generation == session.keyboardGeometry.generation,
           Self.framesMatch(cur.endFrame, endFrame),
           Self.compatibleWill(existing: cur.kind, incoming: kind) {
            if cur.kind == .changeFrame && kind != .changeFrame { cur.kind = kind }
            if cur.endFrame == nil { cur.endFrame = endFrame }
            activeTransition = cur
            return
        }
        let gen = session.keyboardGeometry.beginHostMotion(in: session)
        activeTransition = ActiveTransition(session: session, window: window, generation: gen, kind: kind, endFrame: endFrame)
    }

    package func handleDid(_ kind: TransitionKind, notification n: Notification) {
        guard isLocal(n) else { return }
        syncOwner()
        let didEnd = n.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect

        if let cur = activeTransition {
            guard let session = cur.session,
                  session.state != .destroyed, session.booted,
                  let window = session.view?.window, window === cur.window,
                  matchesScreen(n, of: session),
                  cur.generation == session.keyboardGeometry.generation,
                  !isPanning(in: window) else { return }
            guard Self.didMatches(active: cur, didKind: kind, didEnd: didEnd, screen: window.screen) else { return }
            if kind != .hide && !hasKeys(session) && session !== ownerSession { return }
            activeTransition = nil
            cancelPanFallback()
            if kind == .hide { session.presenter.keyboardEndFrame = nil }
            let overlap = readGuideOverlap(for: session, refit: true)
            session.keyboardGeometry.recordHostRestingSample(overlap, generation: cur.generation, silent: false, in: session)
            if kind == .hide && !hasKeys(session) && ownerSession === session {
                ownerSession = nil
                ownerWindow = nil
            }
            return
        }

        // No active will* transition: accept matched completion notifications (including late did*
        // after an interactive pan released without a will*).
        guard let session = targetSession(for: kind, notification: n),
              session.state != .destroyed, session.booted,
              let window = session.view?.window,
              matchesScreen(n, of: session),
              !isPanning(in: window) else { return }
        if kind != .hide && !hasKeys(session) { return }
        cancelPanFallback()
        if kind == .hide { session.presenter.keyboardEndFrame = nil }
        let overlap = readGuideOverlap(for: session, refit: true)
        session.keyboardGeometry.recordHostRestingSample(overlap, generation: session.keyboardGeometry.generation, silent: false, in: session)
        if kind == .hide && !hasKeys(session) && ownerSession === session {
            ownerSession = nil
            ownerWindow = nil
        }
    }

    /// Compute the guide-based overlap for `session` using `UIKeyboardLayoutGuide` (never the
    /// notification's frame). Matches D9's `ExactView.fitKeyboard` formula.
    package func readGuideOverlap(for session: ExactSession, refit: Bool) -> Double {
        #if DEBUG
        if let override = guideOverlapOverrideForTests?(session) {
            if refit, let view = session.view, view.window != nil {
                if !session.presenter.applying && !Owner.shared.isServingMain {
                    view.fitKeyboardGuide()
                } else {
                    view.fit(layoutOwner: false)
                }
            }
            return KeyboardGeometryState.normalize(override)
        }
        #endif
        guard let view = session.view, view.window != nil else { return 0 }
        if refit {
            if !session.presenter.applying && !Owner.shared.isServingMain {
                view.fitKeyboardGuide()
            } else {
                view.fit(layoutOwner: false)
            }
        }
        guard hasKeys(session), view.hasKeyboardGuide else { return 0 }
        let guide = view.keyboardGuideFrame
        guard guide.height > 0 else { return 0 }
        let presenter = session.presenter
        let safe = view.safeAreaInsets
        let cover = presenter.viewportFit == "cover" || (!session.booted && session.launchCoversViewport)
        let whole = ExactView.agentSize == nil && (cover || presenter.navigation.wantsWholeView
            || (!session.booted && !ExactEnv.authoredChrome && session.launchWantsWholeView))
        let frame = whole ? view.bounds : view.bounds.inset(by: safe)
        let covered = min(max(0, frame.maxY - max(guide.minY, frame.minY)), frame.height)
        return KeyboardGeometryState.normalize(Double(covered))
    }

    private func isGuideProbeAnimating(for session: ExactSession) -> Bool {
        #if DEBUG
        if let override = probeAnimatingOverrideForTests?(session) { return override }
        #endif
        guard let view = session.view, view.hasKeyboardGuide else { return true }
        return view.keyboardProbeAnimating
    }

    private func scheduleTransferSample(for session: ExactSession) {
        pendingTransferToken += 1
        let token = pendingTransferToken
        let gen = session.keyboardGeometry.generation
        DispatchQueue.main.async { [weak self, weak session] in
            guard let self, let session, self.pendingTransferToken == token else { return }
            guard self.activeTransition == nil,
                  self.panState == nil,
                  session.state != .destroyed, session.booted,
                  self.ownerSession === session,
                  self.hasKeys(session),
                  session.keyboardGeometry.generation == gen else { return }
            let overlap = self.readGuideOverlap(for: session, refit: true)
            session.keyboardGeometry.recordHostRestingSample(overlap, generation: gen, silent: false, in: session)
        }
    }

    private func findActiveEditorSession() -> ExactSession? {
        #if DEBUG
        if let override = ownerSessionOverrideForTests, override.state != .destroyed, override.booted {
            return override
        }
        #endif
        for weak in ExactSession.live.values {
            guard let s = weak.session, s.state != .destroyed, s.booted,
                  s.view?.window != nil, s.presenter.hasKeyboardEditor else { continue }
            return s
        }
        return nil
    }

    private func hasKeys(_ session: ExactSession) -> Bool {
        #if DEBUG
        if let override = ownerSessionOverrideForTests { return override === session }
        #endif
        return session.presenter.hasKeyboardEditor
    }

    /// The latest keyboard end frame for the window's active Exact editor, in window coordinates.
    /// Notifications cover the whole screen, so require an editor in this window. Every writer of
    /// `keyboardEndFrame` refits the session and samples the owners again, even if the guide stays put.
    package func shownKeys(in window: UIWindow) -> CGRect? {
        guard let end = sessionOwningKeys(in: window)?.presenter.keyboardEndFrame else { return nil }
        return window.convert(end, from: window.screen.coordinateSpace)
    }

    private func sessionOwningKeys(in window: UIWindow) -> ExactSession? {
        if let owner = ownerSession, owner.state != .destroyed, owner.booted,
           owner.view?.window === window, hasKeys(owner) {
            return owner
        }
        for weak in ExactSession.live.values {
            guard let s = weak.session, s.state != .destroyed, s.booted,
                  s.view?.window === window, hasKeys(s) else { continue }
            return s
        }
        return nil
    }

    private func targetSession(for kind: TransitionKind, notification n: Notification) -> ExactSession? {
        if let active = findActiveEditorSession(), matchesScreen(n, of: active) {
            return active
        }
        if let owner = ownerSession, owner.state != .destroyed, owner.booted, matchesScreen(n, of: owner) {
            if kind == .hide || hasKeys(owner) { return owner }
        }
        return nil
    }

    private func isLocal(_ n: Notification) -> Bool {
        (n.userInfo?[UIResponder.keyboardIsLocalUserInfoKey] as? Bool) == true
    }

    private func matchesScreen(_ n: Notification, of session: ExactSession) -> Bool {
        guard let window = session.view?.window else { return false }
        if let screen = n.object as? UIScreen { return window.screen === screen }
        return true
    }

    private func isPanning(in window: UIWindow?) -> Bool {
        guard let window else { return false }
        return KeyboardSampleIOS.existing(in: window)?.followsFinger == true
    }

    private func cancelIfMatching(_ session: ExactSession) {
        if activeTransition?.session === session {
            activeTransition = nil
        }
        if panState?.session === session { cancelPanFallback() }
    }

    package func cancelPanFallback() {
        panState = nil
        displayLink?.invalidate()
        displayLink = nil
    }

    private func startDisplayLink() {
        displayLink?.invalidate()
        let link = CADisplayLink(target: self, selector: #selector(displayLinkTick))
        link.add(to: .main, forMode: .common)
        displayLink = link
    }

    private static func compatibleWill(existing: TransitionKind, incoming: TransitionKind) -> Bool {
        if existing == incoming { return true }
        if existing == .changeFrame || incoming == .changeFrame { return true }
        return false
    }

    private static func didMatches(active: ActiveTransition, didKind: TransitionKind, didEnd: CGRect?, screen: UIScreen) -> Bool {
        switch (active.kind, didKind) {
        case (.show, .hide), (.hide, .show):
            return false
        case (.show, .changeFrame):
            if let didEnd, !isOnscreen(didEnd, screen: screen) { return false }
        case (.hide, .changeFrame):
            if let didEnd, isOnscreen(didEnd, screen: screen) { return false }
        default:
            break
        }
        if let expected = active.endFrame, let actual = didEnd, !framesMatch(expected, actual) {
            return false
        }
        return true
    }

    private static func isOnscreen(_ frame: CGRect, screen: UIScreen) -> Bool {
        frame.height > 0 && frame.minY < screen.bounds.maxY - 0.5
    }

    private static func framesMatch(_ a: CGRect?, _ b: CGRect?) -> Bool {
        guard let a, let b else { return true }
        return abs(a.origin.x - b.origin.x) <= 0.5
            && abs(a.origin.y - b.origin.y) <= 0.5
            && abs(a.size.width - b.size.width) <= 0.5
            && abs(a.size.height - b.size.height) <= 0.5
    }

    #if DEBUG
    package func resetForTests() {
        cancelPanFallback()
        activeTransition = nil
        ownerSession = nil
        ownerWindow = nil
        pendingTransferToken += 1
        panWatchDurationForTests = nil
        guideOverlapOverrideForTests = nil
        probeAnimatingOverrideForTests = nil
        ownerSessionOverrideForTests = nil
    }
    #endif
}
#endif
