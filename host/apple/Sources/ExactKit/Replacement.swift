#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif
import Foundation

/// What `ExactApp.apply` answers (LLP 1029.000.002 D9): committed now; held,
/// with what it waits for, by the app until that clears; or refused, with why.
public enum ExactApplyResult: Equatable {
    case applied
    case held(String)
    case refused(String)
}

/// How a held candidate ended other than by being applied, which
/// `ExactAppLifecycle.generationStarted` says.
public enum ExactReplacementOutcome: Equatable {
    /// It failed when it was prepared, and is not tried again.
    case refused
    /// A newer candidate took its place.
    case superseded
    /// Every session it was held for was destroyed, or the producer that
    /// brought it went: the connection `disconnect` or `connect` closed.
    case dropped
}

/// The producer's final result, distinct from `apply`'s immediate answer.
package enum ReplacementCompletion: Equatable {
    case applied
    case ended(ExactReplacementOutcome, String)
}

extension ExactApp {
    /// The running plan applied again in every session with the app's state carried and every view built new: a
    /// fresh build of what the screens show, which the test runner compares with what the steps left (`rebuild`).
    /// Applies synchronously without queuing a held candidate so a refused rebuild never fires later on its own.
    func rebuild() -> Bool {
        if let plan = lastPlan {
            guard !transaction, replacements.interactionHold(checkMarked: nil) == nil else { return false }
            guard commitTogether(plan, label: "rebuild", resolver: resolver, token: selectedToken, identity: devGeneration, module: nil, letGo: false, heldFields: { _ in }, commit: { true }) == .applied else { return false }
            for session in sessions where session.state != .destroyed { replacements.supersedeSessionBoot(for: session) }
            return true
        }
        let booted = sessions.filter { $0.booted && $0.state != .destroyed }
        let baked = booted.contains { $0.bootedPlan == nil } ? Runtime.bakedPlan() : Data()
        return !booted.isEmpty && booted.map { $0.apply($0.bootedPlan ?? baked, label: "rebuild") }.allSatisfy { $0 }
    }

    /// `development`: requests in flight hold it for a second at most, as
    /// the web's dev loop does (LLP 1007 §6). `now`: the person asked for it,
    /// so no interaction holds it. `producer`: what brought it, which
    /// `ReplacementQueue.withdraw` names when it goes. `finished` hears a
    /// held one's end.
    package func applyTogether(_ bytes: Data, label: String, resolver candidateResolver: AssetResolver, token: UInt64, identity: String? = nil, module: ExactModule? = nil, development: Bool = false, now: Bool = false, producer: AnyObject? = nil, commit: @escaping () -> Bool, finished: @escaping (ReplacementCompletion) -> Void = { _ in }) -> ExactApplyResult {
        guard !transaction else { return .refused("a replacement is already committing") }
        var requestsSince: TimeInterval?
        var displaced = Set<ObjectIdentifier>()
        return replacements.submit(token: token, now: now, producer: producer, checkMarked: { !displaced.contains(ObjectIdentifier($0)) }, attempt: { [unowned self] in
            if now { endCompositions() }
            let letGo = development && requestsSince.map { ProcessInfo.processInfo.systemUptime - $0 >= 1 } == true
            let result = commitTogether(bytes, label: label, resolver: candidateResolver, token: token, identity: identity, module: module, letGo: letGo, heldFields: { displaced = $0 }, commit: commit)
            if development, result == .held("requests"), requestsSince == nil {
                requestsSince = ProcessInfo.processInfo.systemUptime
                DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.replacements.changed() }
            }
            return result
        }, finished: finished)
    }

    /// The person's own reload, the dev menu's (D9): each composition ends
    /// as it does when the person clicks elsewhere, its marked text kept.
    func endCompositions() {
        for session in sessions where session.state != .destroyed {
            for node in session.presenter.views.values where node.fieldComposing { node.endComposition() }
        }
    }
}

extension NodeView {
    /// What an input method has marked becomes text, as a press elsewhere
    /// makes it (`commitComposition` on the Mac: the input method lets go
    /// first).
    func endComposition() {
        #if os(macOS)
        guard let editor = textArea ?? (field?.currentEditor() as? NSTextView) else { return }
        commitComposition(in: editor)
        #else
        if let textArea {
            textArea.unmarkText()
            if textArea.markedTextRange == nil { finishCompositionIfEnded(text: textArea.text ?? "") }
        } else if let field = selectionField {
            field.unmarkText()
            if field === self.field {
                if field.markedTextRange == nil { finishCompositionIfEnded(text: field.text ?? "") }
                fieldChanged() // UIKit sends no editing change for a commit that changes no text
            } else {
                let text = field.text ?? ""
                if !disabled { typedText(text) }
                if field.markedTextRange == nil {
                    finishCompositionIfEnded(text: text)
                    #if os(iOS)
                    headerSearch?.flushHeldValue()
                    #endif
                }
                applyFieldDirection()
            }
        }
        #endif
    }
}

extension ExactSession {
    func reload() -> Batch { boot(size: nil, fallbackSize: nil) }

    /// A host may replace one session's plan transactionally; app delivery
    /// uses prepare/commit across every attached session instead. It refuses
    /// while an interaction or this session's full-screen transition is under way,
    /// where `ExactApp.apply` holds.
    @discardableResult
    public func apply(_ bytes: Data, label: String = "plan") -> Bool {
        guard app.replacements.interactionHold(for: [self], checkMarked: { $0.presenter?.session === self }) == nil,
              let candidate = prepare(bytes, resolver: app.resolver) else { return false }
        guard candidate.displacedCompositions.isEmpty else { runtime.discardPlan(); return false }
        guard let batch = commit(candidate) else { return false }
        app.replacements.supersedeSessionBoot(for: self)
        app.invalidateDevGeneration()
        presentCommitted(batch, label: label)
        return true
    }

    /// A fresh boot over the running app while its window's full-screen transition is held would lay out at
    /// an extent the window is leaving: it waits for the transition's end, as a replacement does (D9). `nil`
    /// with no transition held.
    func restartAfterTransition(plan: Data? = nil, size: CGSize?) -> Batch? {
        #if os(macOS)
        guard view?.transitionHeld == true else { return nil }
        guard state != .destroyed else {
            return Batch(ops: [], timers: false, motion: false, clock: nil, error: "the session ended")
        }
        let batch = Batch(ops: [], timers: false, motion: false, clock: nil, error: nil, pending: true)
        // Retained per session so a held delivery update neither gets superseded by it nor drops it
        // if the update is withdrawn. A baked reload (`plan == nil`) still waits while an update is held.
        app.replacements.submitSessionBoot(for: self, waitsForUpdate: plan == nil, attempt: { [weak self] in
            guard let self, state != .destroyed else { return .refused("the session ended") }
            let resolved = currentViewportSize(fallback: size)
            let booted = if let plan {
                boot(plan: plan, size: resolved ?? size ?? presenter.viewportSize)
            } else {
                boot(size: resolved, fallbackSize: nil)
            }
            if booted.pending { return .held("full screen") }
            return booted.error.map(ExactApplyResult.refused) ?? .applied
        }, finished: { result in
            if case .ended(.refused, let reason) = result { fputs("exact: reload refused: \(reason)\n", stderr) }
        })
        return batch
        #else
        return nil
        #endif
    }

    func reloadSelectedPlan(_ plan: Data, size: CGSize?) -> Batch {
        guard !app.transaction else {
            return Batch(ops: [], timers: false, motion: false, clock: nil, error: "a replacement is already committing")
        }
        var batch = Batch(ops: [], timers: false, motion: false, clock: nil, error: nil, pending: true)
        let selected = app.selectedToken
        #if os(macOS)
        let startTransitionHeld = view?.transitionHeld == true
        let startTransitionEpoch = view?.fullScreenTransitionEpoch ?? 0
        #endif
        let attempt: () -> ExactApplyResult = { [weak self] in
            guard let self, state != .destroyed else { return .refused("the session ended") }
            #if os(macOS)
            let crossedFullScreen = startTransitionHeld || (view?.fullScreenTransitionEpoch ?? 0) != startTransitionEpoch
            let target = crossedFullScreen ? currentViewportSize(fallback: size) : size
            #else
            let target = size
            #endif
            guard let candidate = prepare(plan, resolver: app.resolver, token: selected, size: target) else {
                if requestsPending { return .held("requests") }
                if modulePending { return .held("module") }
                return .refused(preparationError ?? "the selected plan was not prepared")
            }
            guard let committed = commit(candidate) else {
                if requestsPending { return .held("requests") }
                if modulePending {
                    // The live runner changed during preparation. Try again on the next run-loop turn.
                    app.replacements.changed()
                    return .held("state changed")
                }
                return .refused("the selected plan was not committed")
            }
            batch = committed
            presentCommitted(committed, label: "selected")
            return .applied
        }
        let finished: (ReplacementCompletion) -> Void = { result in
            if case .ended(.refused, let reason) = result {
                fputs("exact: reload refused: \(reason)\n", stderr)
            }
        }
        // A held delivery update is never superseded; retain the reload until the update ends or supersedes it.
        if app.replacements.holdsUpdate {
            app.replacements.submitSessionBoot(for: self, waitsForUpdate: true, attempt: attempt, finished: finished)
            return batch
        }
        // This reload does not own a delivery candidate.
        let result = app.replacements.submit(token: 0, now: true, session: self, attempt: attempt, finished: finished)
        if case .refused(let reason) = result {
            return Batch(ops: [], timers: false, motion: false, clock: nil, error: reason)
        }
        return batch
    }

    /// Only a retained native editor can finish the input method's marked text.
    func displacedCompositions(_ batch: Batch) -> Set<ObjectIdentifier> {
        #if os(macOS)
        let windows = [presenter.viewport.window].compactMap { $0 } + (NSApp?.windows ?? [])
        var displaced = Set<ObjectIdentifier>()
        for window in windows {
            guard let editor = window.firstResponder as? NSTextView, editor.hasMarkedText(),
                  let node = presenter.owner(ofMarked: editor) else { continue }
            if !node.keepsComposition(in: batch) { displaced.insert(ObjectIdentifier(node)) }
        }
        return displaced
        #else
        return []
        #endif
    }
}

#if os(macOS)
extension Presenter {
    func owner(ofMarked editor: NSTextView) -> NodeView? {
        if let node = keyTarget(editor), node.textArea === editor || node.field?.currentEditor() === editor { return node }
        // AppKit can host the shared field editor outside its field's view hierarchy.
        return views.values.first { $0.textArea === editor || $0.field?.currentEditor() === editor }
    }
}

extension NodeView {
    fileprivate func keepsComposition(in batch: Batch) -> Bool {
        guard batch.replacesTree, let presenter else { return false }
        for op in batch.ops {
            switch op.op {
            case .create, .destroy, .renew, .exit: break
            case .props:
                if op.id == id && (op.props["disabled"] == "true" || op.props["editable"] == "false") { return false }
                guard op.props["inert"] == "true" else { continue }
            case .style:
                guard op.style["display"]?.string == "none" || (op.style["visibility"]?.string ?? "visible") != "visible" else { continue }
            default: continue
            }
            if let ancestor = presenter.views[op.id], presenter.logicallyWithin(self, ancestor) { return false }
        }
        return true
    }
}
#endif

/// The newest complete candidate that has to wait (D9): its bytes and its
/// durable commit, never a prepared runner, so the state it carries is the
/// state at its commit. It is tried at the first main run-loop turn with no
/// interaction under way after something changed: an input, a reply, a
/// presented batch.
package final class ReplacementQueue {
    struct Candidate {
        enum Scope {
            case app
            case session(WeakSession)
        }
        // Producer tokens may repeat; every submission has its own identity.
        let id = UUID()
        let token: UInt64
        /// The person asked for it: only a batch being applied or a full-screen transition holds it.
        let now: Bool
        let producer: ObjectIdentifier?
        let scope: Scope
        let sessions: [WeakSession]
        let checkMarked: ((NodeView) -> Bool)?
        let attempt: () -> ExactApplyResult
        let finished: (ReplacementCompletion) -> Void

        func participatingSessions(in app: ExactApp) -> [ExactSession] {
            switch scope {
            case .app:
                return app.sessions.filter { $0.state != .destroyed }
            case .session(let target):
                guard let session = target.session, session.state != .destroyed else { return [] }
                return [session]
            }
        }
    }
    private struct SessionBoot {
        let candidate: Candidate
        /// A reload waits behind a held delivery update; an explicit `boot(plan:size:)` runs once its
        /// own presentation/full-screen hold clears, even while an update waits on requests or a module.
        let waitsForUpdate: Bool
        var waitsOnInteraction = true
        var changedSinceAttempt = true
    }
    unowned let app: ExactApp
    private var candidate: Candidate?
    /// Per-session deferred boots and reloads waiting on a full-screen transition or held delivery
    /// update, kept independent of `candidate` so they neither supersede an update nor disappear if it ends.
    private var sessionBoots: [ObjectIdentifier: SessionBoot] = [:]
    var holdsUpdate: Bool { candidate.map { $0.token != 0 } ?? false }
    private var latestSubmission: UUID?
    /// What the held candidate waits for, and since when.
    private(set) var reason: String?
    private var heldSince: TimeInterval = 0
    /// The hold is an interaction's, which ends without telling anyone; a
    /// module's or requests' is told to `changed`.
    private var waitsOnInteraction = false
    private var observer: CFRunLoopObserver?
    private var scheduled = false
    private var changedSinceAttempt = false
    /// True while a change notice or scheduled retry turn is still queued for the held candidate.
    var retryPending: Bool { scheduled || changedSinceAttempt }
    /// Live sessions whose mounted tree currently sets `deliveryHold=true` (LLP 1030.003 D5).
    private var heldSessions: Set<ObjectIdentifier> = []
    /// Active Exact package sessions holding warm replacements (`"label:key"`).
    private var packageHolds: Set<String> = []
    private var packageHoldObserver: NSObjectProtocol?

    init(_ app: ExactApp) {
        self.app = app
        packageHoldObserver = NotificationCenter.default.addObserver(forName: Notification.Name("exact.replacement.hold"), object: nil, queue: nil) { [weak self] note in
            guard let info = note.object as? [String: Any],
                  let session = info["session"] as? String, let key = info["key"] as? String,
                  let held = info["held"] as? Bool else { return }
            let token = "\(session):\(key)"
            let apply = { [weak self] in
                guard let self else { return }
                if held {
                    packageHolds.insert(token)
                } else if packageHolds.remove(token) != nil {
                    changed()
                }
            }
            if Thread.isMainThread { apply() } else { DispatchQueue.main.async(execute: apply) }
        }
        #if os(macOS)
        watchInput()
        #endif
    }

    deinit {
        if let packageHoldObserver { NotificationCenter.default.removeObserver(packageHoldObserver) }
    }

    /// Record whether `session`'s mounted tree holds warm OTA replacement (`deliveryHold=true`).
    func setSessionHold(_ session: ExactSession, _ held: Bool) {
        let id = ObjectIdentifier(session)
        if held {
            heldSessions.insert(id)
        } else if heldSessions.remove(id) != nil {
            changed()
        }
    }

    /// Apply now, or keep `attempt` until no interaction holds it and try it
    /// then. A held candidate or covered per-session boot it replaces is superseded.
    func submit(token: UInt64, now: Bool = false, producer: AnyObject? = nil, session: ExactSession? = nil, checkMarked: ((NodeView) -> Bool)? = nil, attempt: @escaping () -> ExactApplyResult,
                finished: @escaping (ReplacementCompletion) -> Void) -> ExactApplyResult {
        let sessions = session.map { [$0] } ?? app.sessions
        let scope: Candidate.Scope = session.map { .session(WeakSession($0)) } ?? .app
        let next = Candidate(token: token, now: now, producer: producer.map(ObjectIdentifier.init), scope: scope, sessions: sessions.map(WeakSession.init), checkMarked: checkMarked, attempt: attempt, finished: finished)
        let old = take()
        let supersededBoots = takeSessionBoots(for: scope)
        latestSubmission = next.id
        candidate = next
        if let old { end(old, .superseded, "a newer candidate arrived") }
        for boot in supersededBoots { boot.candidate.finished(.ended(.superseded, "a newer candidate arrived")) }
        guard candidate?.id == next.id else { return .refused("a newer candidate arrived") }
        return tryCandidate(next)
    }

    /// Retain a per-session boot or reload until its presentation/full-screen hold (and, when
    /// `waitsForUpdate` is true, any held delivery update) clears.
    func submitSessionBoot(for session: ExactSession, waitsForUpdate: Bool = false, attempt: @escaping () -> ExactApplyResult,
                           finished: @escaping (ReplacementCompletion) -> Void) {
        let id = ObjectIdentifier(session)
        let next = Candidate(token: 0, now: true, producer: nil, scope: .session(WeakSession(session)), sessions: [WeakSession(session)], checkMarked: nil, attempt: attempt, finished: finished)
        let oldSingle = takeSingleSessionCandidate(for: session)
        let old = sessionBoots.updateValue(SessionBoot(candidate: next, waitsForUpdate: waitsForUpdate), forKey: id)
        if let oldSingle { end(oldSingle, .superseded, "a newer candidate arrived") }
        if let old { old.candidate.finished(.ended(.superseded, "a newer candidate arrived")) }
        observe()
    }

    /// Supersede any pending per-session boot or single-session reload for `session` when a newer
    /// immediate boot or `ExactSession.apply` runs for it.
    func supersedeSessionBoot(for session: ExactSession) {
        let id = ObjectIdentifier(session)
        let boot = sessionBoots.removeValue(forKey: id)
        let single = takeSingleSessionCandidate(for: session)
        stopObservingIfEmpty()
        if let boot { boot.candidate.finished(.ended(.superseded, "a newer candidate arrived")) }
        if let single { end(single, .superseded, "a newer candidate arrived") }
    }

    /// Detach before calling the producer: its callbacks may submit another
    /// candidate. Only this submission can put its held attempt back.
    private func tryCandidate(_ next: Candidate, resuming: Bool = false) -> ExactApplyResult {
        _ = take()
        let interaction = hold(for: next)
        let result = interaction.map(ExactApplyResult.held) ?? next.attempt()
        if case .held(let why) = result {
            guard latestSubmission == next.id else {
                end(next, .superseded, "a newer candidate arrived")
                return result
            }
            candidate = next
            reason = why
            waitsOnInteraction = interaction != nil || why == "composition"
            if !resuming {
                heldSince = ProcessInfo.processInfo.systemUptime
                changedSinceAttempt = true
            }
            observe()
        }
        return result
    }

    /// What a held candidate waits for, once it has waited `seconds`.
    func reason(after seconds: TimeInterval) -> String? {
        ProcessInfo.processInfo.systemUptime - heldSince >= seconds ? reason : nil
    }

    /// A session went: the held candidate is dropped once none it was held for is left.
    func destroyed(_ session: ExactSession) {
        let id = ObjectIdentifier(session)
        if let boot = sessionBoots.removeValue(forKey: id) {
            boot.candidate.finished(.ended(.dropped, "the session was destroyed"))
            stopObservingIfEmpty()
        }
        let removedSession = heldSessions.remove(id) != nil
        let prefix = "\(session.label):"
        let before = packageHolds.count
        packageHolds = packageHolds.filter { !$0.hasPrefix(prefix) }
        if removedSession || packageHolds.count != before { changed() }
        guard let held = candidate,
              !held.sessions.contains(where: { $0.session.map { $0 !== session && $0.state != .destroyed } ?? false })
        else { return }
        _ = take()
        end(held, .dropped, "every session it was held for was destroyed")
    }

    /// `producer` went: the held candidate it brought is dropped, and one
    /// another producer brought stays.
    func withdraw(_ producer: AnyObject, _ why: String) {
        guard let held = candidate, held.producer == ObjectIdentifier(producer) else { return }
        _ = take()
        markSessionBootsChanged()
        end(held, .dropped, why)
    }

    /// Something that may clear a module or requests hold happened.
    func changed() {
        changedSinceAttempt = true
        markSessionBootsChanged()
    }

    private func markSessionBootsChanged() {
        for id in sessionBoots.keys { sessionBoots[id]?.changedSinceAttempt = true }
    }

    private func takeSingleSessionCandidate(for session: ExactSession) -> Candidate? {
        guard let held = candidate, held.token == 0, case .session(let target) = held.scope, target.session === session else { return nil }
        return take()
    }

    private func takeSessionBoots(for scope: Candidate.Scope, only ids: Set<UUID>? = nil) -> [SessionBoot] {
        let removed: [SessionBoot]
        switch scope {
        case .app:
            if let ids {
                let matching = sessionBoots.filter { ids.contains($0.value.candidate.id) }
                removed = Array(matching.values)
                for key in matching.keys { sessionBoots.removeValue(forKey: key) }
            } else {
                removed = Array(sessionBoots.values)
                sessionBoots.removeAll()
            }
        case .session(let target):
            guard let session = target.session else { return [] }
            let key = ObjectIdentifier(session)
            if let ids, let existing = sessionBoots[key], !ids.contains(existing.candidate.id) { return [] }
            guard let boot = sessionBoots.removeValue(forKey: key) else { return [] }
            removed = [boot]
        }
        stopObservingIfEmpty()
        return removed
    }

    private func take() -> Candidate? {
        let old = candidate
        candidate = nil
        reason = nil
        stopObservingIfEmpty()
        return old
    }

    private func stopObservingIfEmpty() {
        guard candidate == nil, sessionBoots.isEmpty else { return }
        if let observer { CFRunLoopRemoveObserver(CFRunLoopGetMain(), observer, .commonModes) }
        observer = nil
    }

    private func readySessionBoot() -> ObjectIdentifier? {
        guard !app.transaction else { return nil }
        let live = app.sessions.filter { $0.state != .destroyed }
        let updateHeld = holdsUpdate
        for (id, boot) in sessionBoots {
            guard let session = boot.candidate.sessions.first?.session, session.state != .destroyed else { return id }
            if boot.waitsForUpdate, updateHeld { continue }
            guard boot.waitsOnInteraction || boot.changedSinceAttempt else { continue }
            if presentationHold(live, fullScreen: [session]) == nil { return id }
        }
        return nil
    }

    private func end(_ held: Candidate, _ outcome: ExactReplacementOutcome, _ why: String) {
        app.lifecycle?.replacementEnded(app, token: held.token, outcome: outcome, reason: why)
        held.finished(.ended(outcome, why))
    }

    private func observe() {
        guard observer == nil else { return }
        observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, true, 0) { [weak self] _, _ in
            self?.turn()
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }

    /// Before the main run loop sleeps: an interaction still under way says
    /// so; one that has ended, or a change, tries the candidate on the next
    /// turn, outside whatever the loop was doing.
    private func turn() {
        guard !scheduled else { return }
        let bootReady = readySessionBoot()
        let candidateReady: Bool
        if let held = candidate, waitsOnInteraction || changedSinceAttempt {
            if let hold = hold(for: held) {
                reason = hold; waitsOnInteraction = true; changedSinceAttempt = true
                candidateReady = false
            } else {
                candidateReady = true
            }
        } else {
            candidateReady = false
        }
        guard candidateReady || bootReady != nil else { return }
        scheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            scheduled = false
            if let held = candidate, waitsOnInteraction || changedSinceAttempt, hold(for: held) == nil {
                changedSinceAttempt = false
                let priorBootIds = Set(sessionBoots.values.map(\.candidate.id))
                let result = tryCandidate(held, resuming: true)
                switch result {
                case .held:
                    break // Candidate waits on its own condition; let any ready session boot proceed.
                case .refused(let why):
                    markSessionBootsChanged()
                    app.lifecycle?.replacementEnded(app, token: held.token, outcome: .refused, reason: why)
                    held.finished(.ended(.refused, why))
                case .applied:
                    let superseded = takeSessionBoots(for: held.scope, only: priorBootIds)
                    for boot in superseded { boot.candidate.finished(.ended(.superseded, "a newer candidate arrived")) }
                    held.finished(.applied)
                    if !sessionBoots.isEmpty { observe() }
                    return
                }
            }
            if let id = readySessionBoot(), var boot = sessionBoots.removeValue(forKey: id) {
                stopObservingIfEmpty()
                guard let session = boot.candidate.sessions.first?.session, session.state != .destroyed else {
                    boot.candidate.finished(.ended(.dropped, "the session was destroyed"))
                    if !sessionBoots.isEmpty { observe() }
                    return
                }
                boot.changedSinceAttempt = false
                let result = boot.candidate.attempt()
                switch result {
                case .held(let why):
                    boot.waitsOnInteraction = why == "presentation" || why == "full screen" || why == "state changed"
                    if sessionBoots[id] == nil { sessionBoots[id] = boot }
                    observe()
                case .refused(let why):
                    boot.candidate.finished(.ended(.refused, why))
                    if !sessionBoots.isEmpty { observe() }
                case .applied:
                    boot.candidate.finished(.applied)
                    if !sessionBoots.isEmpty { observe() }
                }
            }
        }
    }

    private func hold(for candidate: Candidate) -> String? {
        let participants = candidate.participatingSessions(in: app)
        guard candidate.now else { return interactionHold(for: participants, checkMarked: candidate.checkMarked) }
        return presentationHold(app.sessions.filter { $0.state != .destroyed }, fullScreen: participants)
    }

    /// What holds even the person's own replacement: a batch being applied, so it never runs inside one, or a
    /// participating window in a full-screen transition, whose extent and display mode reach the runtime
    /// together at its end (`ExactView.holdFullScreenTransition`, LLP 1039 D7).
    private func presentationHold(_ sessions: [ExactSession], fullScreen: [ExactSession]? = nil) -> String? {
        if sessions.contains(where: \.presentingPriorTree) { return "presentation" }
        #if os(macOS)
        if (fullScreen ?? sessions).contains(where: { $0.view?.transitionHeld == true }) { return "full screen" }
        #endif
        return nil
    }

    /// What the person holds now (D7, D9; LLP 1030.003 D5), asked of the
    /// platform and not of the app's own gestures: text an input method has
    /// marked, a button or a touch down, a gesture in flight. The cheap
    /// answers come first, for a candidate that asks at every turn of the
    /// run loop. What holds the person's own replacement holds this too.
    var interactionHold: String? { interactionHold(checkMarked: nil) }

    func interactionHold(for participating: [ExactSession]? = nil, checkMarked: ((NodeView) -> Bool)?) -> String? {
        let sessions = app.sessions.filter { $0.state != .destroyed }
        if let hold = presentationHold(sessions, fullScreen: participating ?? sessions) { return hold }
        #if os(macOS)
        if composing(sessions, checkMarked: checkMarked) { return "composition" }
        #endif
        if pressed(sessions) { return "pointer" }
        // A grouped reorder the keyboard lifted holds no button.
        if sessions.contains(where: { $0.presenter.reorders.groupActive }) { return "gesture" }
        #if os(macOS)
        // A loop AppKit runs for a menu, a control's press or a scroller keeps its events from every view.
        if !trackpad.isEmpty || RunLoop.main.currentMode == .eventTracking { return "gesture" }
        #endif
        for root in windows(of: sessions) {
            if let hold = held(under: root) { return hold }
            #if !os(macOS)
            if transitioning((root as? UIWindow)?.rootViewController) { return "gesture" }
            #endif
        }
        if sessions.contains(where: { heldSessions.contains(ObjectIdentifier($0)) }) || !packageHolds.isEmpty { return "app" }
        return nil
    }

    /// Each window a session is in, once.
    private func windows(of sessions: [ExactSession]) -> [PlatformView] {
        var seen = Set<ObjectIdentifier>()
        #if os(macOS)
        // The frame view, so the title bar's and the toolbar's views are under it.
        let roots = sessions.compactMap { $0.presenter.viewport.window }.compactMap { $0.contentView?.superview ?? $0.contentView }
        #else
        let roots: [PlatformView] = sessions.compactMap { $0.presenter.viewport.window }
        #endif
        return roots.filter { seen.insert(ObjectIdentifier($0)).inserted }
    }

    /// What a view under `root` says the person holds: a gesture recognizer
    /// that has begun and not ended and, on UIKit, a first responder with
    /// marked text or a scroll view tracking, dragging or decelerating. UIKit
    /// cancels a view's touch when a scroll view's pan takes it, with the
    /// finger still down
    /// ([`cancelsTouchesInView`](https://developer.apple.com/documentation/uikit/uigesturerecognizer/cancelstouchesinview)).
    private func held(under root: PlatformView) -> String? {
        var views = [root]
        while let view = views.popLast() {
            #if os(macOS)
            let recognizers = view.gestureRecognizers
            #else
            if view.isFirstResponder, (view as? UITextInput)?.markedTextRange != nil { return "composition" }
            if let scroll = view as? UIScrollView, scroll.isTracking || scroll.isDragging || scroll.isDecelerating { return "gesture" }
            let recognizers = view.gestureRecognizers ?? []
            #endif
            for recognizer in recognizers where recognizer.state == .began || recognizer.state == .changed {
                #if os(iOS)
                // A pointer resting over a view is no gesture: its recognizer stays begun while it rests.
                if recognizer is UIHoverGestureRecognizer { continue }
                #endif
                return "gesture"
            }
            views.append(contentsOf: view.subviews)
        }
        return nil
    }

    #if os(macOS)
    /// Marked text is its window's first responder's, in a window that is not key too.
    private func composing(_ sessions: [ExactSession], checkMarked: ((NodeView) -> Bool)?) -> Bool {
        let windows = sessions.compactMap { $0.presenter.viewport.window } + (NSApp?.windows ?? [])
        return windows.contains { window in
            guard let client = window.firstResponder as? NSTextInputClient, client.hasMarkedText() else { return false }
            guard let checkMarked, let editor = client as? NSTextView else { return true }
            for session in sessions {
                if let owner = session.presenter.owner(ofMarked: editor) { return !checkMarked(owner) }
            }
            return true
        }
    }

    /// The mouse buttons down, as the hardware has them
    /// (`NSEvent.pressedMouseButtons`): a press AppKit tracks in a control, a
    /// scroller, a menu or the title bar reaches no view of Exact's. A
    /// test's stands in for it.
    var hardwareButtons: () -> Int = { NSEvent.pressedMouseButtons }
    /// A button went down in this app's events and is still down. Only such
    /// a press holds: its release turns this app's run loop (the up arrives,
    /// or the loop that took it ends), and another app's would not.
    private var pressedHere = false

    private func pressed(_ sessions: [ExactSession]) -> Bool {
        #if EXACT_AGENT
        // The driver's held contact: its events are posted, so no button is down to `pressedMouseButtons`.
        if sessions.contains(where: { $0.agentBox?.contact != nil }) { return true }
        #endif
        releasedIfUp()
        return pressedHere
    }

    private func releasedIfUp() {
        if pressedHere, hardwareButtons() == 0 { pressedHere = false; changed() }
    }

    /// The trackpad gestures whose fingers are down, by their events' type.
    private var trackpad = Set<UInt>()
    /// Those down as the app resigned active: their lift goes to the app the
    /// person moved to. They hold until this app hears its next press or
    /// gesture, which begins after they lifted, as `pressedMouseButtons`
    /// holds a button until the hardware says it is up.
    private var trackpadBeforeResigning = Set<UInt>()
    private var watching: [Any] = []

    /// Hears each press, scroll, magnify and rotate before its window does
    /// (`NSEvent.addLocalMonitorForEvents`): a pan or a pinch on the trackpad
    /// presses no button. A release, and AppKit's word that the window
    /// server finished a drag, say a press may be over.
    private func watchInput() {
        watching = [
            NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown, .leftMouseUp, .rightMouseUp, .otherMouseUp, .appKitDefined,
                                                        .scrollWheel, .magnify, .rotate]) { [weak self] event in
                self?.hear(event)
                return event
            } as Any,
            // A scroll view takes the rest of a gesture, its lift included, and says only when its
            // scrolling ends, momentum and all: the hold lasts that long.
            NotificationCenter.default.addObserver(forName: NSScrollView.didEndLiveScrollNotification, object: nil, queue: nil) { [weak self] _ in
                self?.lifted(.scrollWheel)
            },
            NotificationCenter.default.addObserver(forName: NSApplication.didResignActiveNotification, object: nil, queue: nil) { [weak self] _ in
                guard let self else { return }
                trackpadBeforeResigning = trackpad
            },
        ]
    }

    /// An event the monitor brought. A press is this app's from its down. A
    /// gesture's fingers are down from the phase that begins it (resting,
    /// `mayBegin`, too) until `ended` or `cancelled`; momentum has no phase
    /// of this kind, the fingers having lifted.
    func hear(_ event: NSEvent) {
        if !trackpadBeforeResigning.isEmpty, [.leftMouseDown, .rightMouseDown, .otherMouseDown, .scrollWheel, .magnify, .rotate].contains(event.type) {
            let before = trackpad
            trackpad.subtract(trackpadBeforeResigning)
            trackpadBeforeResigning = []
            if trackpad != before { changed() }
        }
        switch event.type {
        case .leftMouseDown, .rightMouseDown, .otherMouseDown:
            pressedHere = true
            // A loop that tracks the press takes its release too. In the default mode the run
            // loop is the app's again, and the hardware says whether the button came up.
            RunLoop.main.perform(inModes: [.default]) { [weak self] in self?.releasedIfUp() }
        case .scrollWheel, .magnify, .rotate:
            let phase = event.phase
            if phase.isEmpty { return }
            if phase.isDisjoint(with: [.ended, .cancelled]) { trackpad.insert(event.type.rawValue) } else { lifted(event.type) }
        default: releasedIfUp()
        }
    }

    /// The fingers of a gesture lifted, said by whoever tracked it: this
    /// monitor, a scroll view, or AppKit's swipe tracking (`BackSwipe`).
    package func lifted(_ type: NSEvent.EventType) {
        if trackpad.remove(type.rawValue) != nil { changed() }
    }

    #else
    /// The touches UIKit has delivered and not yet ended, and the presses of
    /// a remote's or a game controller's buttons, held weakly: UIKit owns
    /// them and ends them. A press has no touch: tvOS's Select arrives as a
    /// [`UIPressesEvent`](https://developer.apple.com/documentation/uikit/uipressesevent)
    /// alone. A keyboard's key is not kept, as on the Mac.
    let touches = NSHashTable<UITouch>.weakObjects()
    let presses = NSHashTable<UIPress>.weakObjects()

    /// A touch or a button is down.
    var contactDown: Bool {
        touches.allObjects.contains { $0.phase != .ended && $0.phase != .cancelled }
            || presses.allObjects.contains { $0.phase != .ended && $0.phase != .cancelled }
    }

    private func pressed(_ sessions: [ExactSession]) -> Bool { contactDown }

    /// Whether `controller` or one under it is in a transition: a push or a
    /// pop, interactive or not, a presentation or a dismissal
    /// ([`transitionCoordinator`](https://developer.apple.com/documentation/uikit/uiviewcontroller/transitioncoordinator)).
    private func transitioning(_ controller: UIViewController?) -> Bool {
        guard let controller else { return false }
        if controller.transitionCoordinator != nil || controller.children.contains(where: transitioning) { return true }
        // A child answers with its ancestor's presented controller: follow each once.
        guard let presented = controller.presentedViewController, presented.presentingViewController === controller else { return false }
        return transitioning(presented)
    }

    /// An event of a session's window, before UIKit delivers it (`ExactWindow.sendEvent`).
    func receive(_ event: UIEvent) {
        for touch in event.allTouches ?? [] where touch.phase != .ended && touch.phase != .cancelled { touches.add(touch) }
        for press in (event as? UIPressesEvent)?.allPresses ?? [] where press.key == nil && press.phase != .ended && press.phase != .cancelled { presses.add(press) }
        WindowPresses.shared.touchesLifted(in: event)
        changed()
    }

    /// Hears the touches and the presses in `window`, an embedder's that is
    /// not an `ExactWindow` (whose `sendEvent` hears them), a native control's
    /// beside a session's viewport included: one recognizer per window, which
    /// recognizes nothing and delays nothing.
    func observe(_ window: UIWindow?) {
        guard let window, !(window is ExactWindow),
              !(window.gestureRecognizers ?? []).contains(where: { $0 is ReplacementContact }) else { return }
        let contact = ReplacementContact(target: nil, action: nil)
        contact.queue = self
        contact.cancelsTouchesInView = false
        contact.delaysTouchesBegan = false
        contact.delaysTouchesEnded = false
        window.addGestureRecognizer(contact)
    }
    #endif
}

#if canImport(UIKit)
final class ReplacementContact: UIGestureRecognizer {
    weak var queue: ReplacementQueue?
    override func canPrevent(_ preventedGestureRecognizer: UIGestureRecognizer) -> Bool { false }
    override func canBePrevented(by preventingGestureRecognizer: UIGestureRecognizer) -> Bool { false }
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) { queue?.receive(event) }
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) { ended(event) }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) { ended(event) }
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent) { queue?.receive(event) }
    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent) { ended(event) }
    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent) { ended(event) }
    /// Fails once the last touch and the last button are up, so UIKit resets it for the next sequence.
    private func ended(_ event: UIEvent) {
        queue?.receive(event)
        if queue?.contactDown != true { state = .failed }
    }
}
#endif

private extension ExactSession {
    var presentingPriorTree: Bool { isApplyingPresentation || insideApply || landing || fillLanding }
}
