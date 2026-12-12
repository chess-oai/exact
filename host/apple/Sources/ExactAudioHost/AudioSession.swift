// @ref LLP 1096 D8, LLP 1133.009 D7. The app's one AVAudioSession owner: the
// only `setCategory` caller, so the sound arm, a video with sound, a canvas's
// audio and a package's capture all run in one session the owner composes.
// iOS and tvOS only: AVAudioSession is unavailable on the Mac, where the arm
// starts its engine with no category and a capture's claim composes nothing.
//
// The app holds `.ambient`, `.playback`, or `.playback` with `.mixWithOthers`
// (`playback-mix`). With no holder, claim or active call it rests: `.ambient`, or for
// `playback-mix` the app's own configuration, which already mixes, so its
// category never changes under output that is running. Before a GPU module
// makes a surface, an unclaimed session takes its resting configuration
// without activation, so an output opened before its `exact:audio` request
// mixes (and, under `playback-mix`, is already in the category the request
// asks for: a change while that output plays interrupts other apps' audio).
// A media player takes it too, when it is made. A muted video never holds the
// session, but AVPlayer activates the session as it finds it once it plays,
// and iOS's default category, `.soloAmbient`, does not mix: left there, a
// silent background video would stop other apps' audio.
//
// A capture (a microphone, LLP 1133.009) claims the session: while any claim
// is held the category is `.playAndRecord`, with the mode and options of the
// claim that started the running capture, so the app's own sound still plays
// (`.record` would silence it); the category changes when the first claim
// comes and when the last goes, and nowhere else while one is held. Each claim
// hears the owner's interruptions, their ends, media-services resets and
// route changes, observed once for the process on the main queue; so does
// each holder of sound that listens (the sound arm).
//
// Speech claims too (LLP 1133.012 D4): a queue that speaks holds one, of a
// spoken type, and the process's speech configuration is the strongest held
// (`playback` over `transient-solo` over `transient`), all `.playback`. The
// session changes for speech only while no other I/O runs (no capture, no
// live player, no holder left once an idle sound arm has been asked to stop),
// since a change stops a running engine or player; until then speech plays in
// the session as it stands, and the next boundary at which nothing runs
// applies it. When the last speech claim goes and nothing else runs, the
// session is given up with `.notifyOthersOnDeactivation`, so what a prompt
// ducked or interrupted comes back.
//
// A call claims too (LLP 1133.033 D10), made by `@exact/calls` when CallKit
// starts or answers a call: `.playAndRecord` in `.voiceChat` (`.videoChat`
// for a video call), set before the action is fulfilled, and never
// activated here: the system activates a call's session
// (`provider(_:didActivate:)`), and an app that activates first blocks the
// phone session. Until its last claim ends and the system deactivates it,
// no other path changes the category or activation: captures and the app's
// own sound use the call's configuration. The claim lasts while any call
// does; when the last ends, the app's category comes back at the deactivation
// that follows, or at once, without activating, when already inactive.
//
// Every category and activation change runs on one serial queue, in the
// order the owner decided it on the main thread. Activating can take hundreds
// of milliseconds (Apple flags it as a hang risk on the main thread), so a
// capture's claim made `deferred` returns at once and changes the session on
// that queue; its claimant hears 5 once the session is active, or 6 when it
// would not activate, before starting its engine. Every other change waits
// on the queue from the main thread, as it always waited for the session.
#if os(iOS) || os(tvOS)
import AVFoundation
import ExactKit
import Foundation
import UIKit

protocol AudioSessionBackend: AnyObject {
    var category: AVAudioSession.Category { get }
    var categoryOptions: AVAudioSession.CategoryOptions { get }
    var mode: AVAudioSession.Mode { get }
    var secondaryAudioShouldBeSilencedHint: Bool { get }
    func setCategory(_ category: AVAudioSession.Category, mode: AVAudioSession.Mode, options: AVAudioSession.CategoryOptions) throws
    func setActive(_ active: Bool, options: AVAudioSession.SetActiveOptions) throws
}

extension AVAudioSession: AudioSessionBackend {}

package enum AudioSession {
    /// Wire the audio session and AVFoundation layer checks into ExactKit's core hooks.
    package static func claim() {
        MediaLink.audioSession = AudioSessionCalls(
            beginPresentation: beginPresentation,
            endPresentation: endPresentation,
            backgroundExecutionEligible: backgroundExecutionEligible,
            enteredBackground: enteredBackground
        )
        MediaLink.isRenderServerMediaLayer = { layer in
            #if os(iOS)
            layer is AVPlayerLayer || layer is AVSampleBufferDisplayLayer || layer is AVCaptureVideoPreviewLayer
            #else
            layer is AVPlayerLayer || layer is AVSampleBufferDisplayLayer
            #endif
        }
    }
    nonisolated(unsafe) static var session: any AudioSessionBackend = AVAudioSession.sharedInstance()
    nonisolated(unsafe) static var notifications = NotificationCenter.default {
        didSet {
            guard notifications !== oldValue else { return }
            observers.forEach(oldValue.removeObserver)
            observers.removeAll()
            invalidateBackend(clearApplied: true, clearActive: false)
        }
    }
    /// Where the session is changed, in order (file doc).
    static let queue = DispatchQueue(label: "exact.audio-session", qos: .userInitiated)
    /// Tracks cancellation and failure of a deferred capture activation shared with joining claims.
    private final class DeferredActivation: @unchecked Sendable {
        private let lock = NSLock()
        private var _cancelled = false
        private var _failed = false
        var isCancelled: Bool { lock.lock(); defer { lock.unlock() }; return _cancelled }
        var isFailed: Bool { lock.lock(); defer { lock.unlock() }; return _failed }
        func cancel() { lock.lock(); _cancelled = true; lock.unlock() }
        func markFailed() { lock.lock(); _failed = true; lock.unlock() }
    }
    nonisolated(unsafe) private static var pendingActivation: DeferredActivation?
    /// Last confirmed backend state of `AVAudioSession`: mutated ONLY on `queue` after each
    /// session call succeeds (never optimistically before), and cleared on failure/deactivation/reset.
    private struct BackendState: Equatable {
        var applied: Configuration?
        var active = false
        var activatedConfiguration: Configuration?
    }
    /// Serial-queue-owned ground truth of `AVAudioSession`.
    nonisolated(unsafe) private static var backend = BackendState()
    /// Main-thread snapshot published once `queue` settles (and only when not superseded by a newer transition).
    nonisolated(unsafe) private static var published = BackendState()
    /// Monotonic counter incremented on main for every session transition or invalidation.
    nonisolated(unsafe) private static var generation: UInt64 = 0
    /// Read-only accessors for tests inspecting confirmed session state.
    static var isActive: Bool { published.active }
    static var appliedConfiguration: Configuration? { published.applied }
    static var lastActivatedConfiguration: Configuration? { published.activatedConfiguration }
    /// `app.json`'s `audio_session`, baked into the Info.plist as
    /// `ExactAudioSession`. Both playback values ignore the ring/silent
    /// switch; `playback-mix` also leaves other apps' audio at its level.
    struct Configuration: Equatable {
        let category: AVAudioSession.Category
        let mode: AVAudioSession.Mode
        let options: AVAudioSession.CategoryOptions
        init(_ value: String?) {
            self.init(category: value == "playback" || value == "playback-mix" ? .playback : .ambient,
                      options: value == "playback-mix" ? [.mixWithOthers] : [])
        }
        init(category: AVAudioSession.Category, mode: AVAudioSession.Mode = .default,
             options: AVAudioSession.CategoryOptions) {
            self.category = category; self.mode = mode; self.options = options
        }
    }
    /// The app's category and options, settable together for tests.
    nonisolated(unsafe) static var configuration = Configuration(Bundle.main.object(forInfoDictionaryKey: "ExactAudioSession") as? String)
    /// The session with nothing holding it. Returning to ambient exists to stop
    /// interrupting other apps' audio, which a mixing configuration never does.
    static var resting: Configuration {
        configuration.options.contains(.mixWithOthers) ? configuration : Configuration(nil)
    }
    /// What wants the app's category now: the sound arm and a canvas's audio
    /// for as long as they run, and each video while it has sound. A want
    /// whose activation failed (during a call) stays, and is activated again
    /// when the interruption ends with `shouldResume`.
    nonisolated(unsafe) private static var holders: Set<ObjectIdentifier> = []
    /// Every live media player, muted or not: deactivating the session would
    /// stop a running one, so the session is only given up when none is left.
    nonisolated(unsafe) private static var players: Set<ObjectIdentifier> = []
    nonisolated(unsafe) private static var observers: [NSObjectProtocol] = []

    /// A capture's claim: its mode, options, whether it may run in the
    /// background, and what it is told (1 interrupted, 2 the interruption
    /// ended, 3 media services were reset, 4 the route changed).
    struct Capture {
        let mode: AVAudioSession.Mode, options: AVAudioSession.CategoryOptions, background: Bool
        let events: (UInt32) -> Void
    }
    nonisolated(unsafe) private static var captures: [UInt64: Capture] = [:]
    nonisolated(unsafe) private static var nextCapture: UInt64 = 0
    /// The first capture's mode and options, kept until the last capture ends
    /// (LLP 1133.009 D3, D7), including while a call defers applying them.
    nonisolated(unsafe) private static var configuring: Capture?

    /// A queue's speech claim (LLP 1133.012 D4): its spoken type and what it is told.
    struct Speech {
        let type: String, events: (UInt32) -> Void
    }
    nonisolated(unsafe) private static var speeches: [UInt64: Speech] = [:]
    /// The spoken type whose configuration the session has now, if any.
    nonisolated(unsafe) package private(set) static var spoken: String?
    /// Holders that stop when idle: the sound arm's engine with no voice
    /// submitted and not ended. Each answers whether it let its hold go.
    nonisolated(unsafe) private static var idlers: [ObjectIdentifier: () -> Bool] = [:]
    nonisolated(unsafe) private static var composing = false
    /// The calls' claims, and whether the system has activated their session.
    nonisolated(unsafe) private static var calls: Set<UInt64> = []
    nonisolated(unsafe) private(set) static var callActive = false
    /// Whether any call is ringing, active, or on hold (keeps `PageFacts.frozen`
    /// false from `reportNewIncomingCall` until the last call ends; LLP 1133.033 D12).
    nonisolated(unsafe) private(set) static var callAlive = false
    /// Kept through system deactivation so a media-services reset can restore it.
    nonisolated(unsafe) private static var callMode: AVAudioSession.Mode?
    /// The call owns the session until its last claim ends and the system deactivates it.
    static var inCall: Bool { !calls.isEmpty || callActive }
    package static let spokenTypes = ["transient", "transient-solo", "playback"]

    /// Activation alone grants no background execution: an owner must be
    /// running, under a category and mode eligible for background audio.
    nonisolated(unsafe) private static var activated: Set<ObjectIdentifier> = []
    nonisolated(unsafe) private static var running: [ObjectIdentifier: () -> Bool] = [:]
    nonisolated(unsafe) private static var lastEligibility = false
    nonisolated(unsafe) private static var backgroundCheck: DispatchWorkItem?
    nonisolated(unsafe) private static var backgrounding = false
    /// Background execution sources (iOS/tvOS): a system-activated call; an activated
    /// background capture or playback speech claim; or an activated, running sound
    /// or audible AVPlayer owner. Canvas audio releases on the background edge.
    /// All require the audio background mode;
    /// non-call owners use the effective playback/playAndRecord category. Video
    /// owners report timeControlStatus == .playing, never waiting or merely unpaused.
    static func backgroundExecutionEligible() -> Bool {
        guard (Bundle.main.object(forInfoDictionaryKey: "UIBackgroundModes") as? [String] ?? []).contains("audio") else { return false }
        if callActive || callAlive { return true }
        guard published.active, !inCall else { return false }
        let category = published.applied?.category
        guard category == .playback || category == .playAndRecord else { return false }
        return holders.contains { activated.contains($0) && running[$0]?() == true }
            || captures.values.contains { $0.background }
            || speeches.values.contains { $0.type == "playback" }
    }

    nonisolated(unsafe) private static var presentationDepth = 0
    nonisolated(unsafe) private static var eligibilityOwed = false

    /// A sound op can change eligibility before its tree is presented. Publish
    /// that change only after every enclosing presentation has finished.
    static func beginPresentation() { presentationDepth += 1 }
    static func endPresentation() {
        presentationDepth -= 1
        if presentationDepth == 0, eligibilityOwed {
            eligibilityOwed = false
            playbackChanged()
        }
    }

    /// Owners report pause, end and failure on main. The mixer's live count
    /// is atomic, with no main-thread callback; while hidden, sample it through
    /// sequences and until the final finite voice ends.
    package static func playbackChanged() {
        guard !backgrounding else { return }
        guard presentationDepth == 0 else { eligibilityOwed = true; return }
        if AppBackground.now {
            for holder in Array(holders) where running[holder]?() == false { _ = idlers[holder]?() }
        }
        let eligible = backgroundExecutionEligible()
        if eligible != lastEligibility {
            lastEligibility = eligible
            if AppBackground.now { PageFacts.changed() }
        }
        if AppBackground.now, eligible, !running.isEmpty, backgroundCheck == nil {
            let check = DispatchWorkItem {
                backgroundCheck = nil
                playbackChanged()
            }
            backgroundCheck = check
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05, execute: check)
        } else if !AppBackground.now || !eligible {
            backgroundCheck?.cancel()
            backgroundCheck = nil
        }
    }
    /// For tests: the next activation fails with this, as it can during a call.
    nonisolated(unsafe) static var nextHoldFailure: Error?
    private static var unclaimed: Bool { holders.isEmpty && captures.isEmpty && configuring == nil && speeches.isEmpty && !inCall }

    /// Prepare for output that can start before anything holds the session (a
    /// GPU module's before its `exact:audio` request, a new media player's):
    /// the resting configuration. No activation, and no change to a held or
    /// claimed session. The driver's frozen clock opens no output; platform
    /// timing does.
    package static func prepareForOutput() {
        guard !ExactEnv.agentFreezes else { return }
        observe()
        try? applyTarget(deriveTarget(for: .prepare))
    }

    /// `holder` plays sound: the session takes the app's category and options and is
    /// active while anything wants it. A failure to activate throws, and the
    /// want stays for the interruption's end to activate.
    package static func hold(_ holder: ObjectIdentifier, running plays: @escaping () -> Bool = { true }) throws {
        defer { playbackChanged() }
        running[holder] = plays
        holders.insert(holder)
        observe()
        try applyTarget(deriveTarget(for: .reconcile()))
    }

    /// `holder` no longer plays sound. With nothing left wanting it, a
    /// playback app goes back to `.ambient`, which mixes with other apps'
    /// audio, as Bluesky's player does on re-mute; `playback-mix` already
    /// mixes, so it stays. A muted player keeps
    /// running, so the session itself is given up (telling other apps they
    /// may resume) only once no player is left. A capture's category stays;
    /// a call keeps its category and activation.
    package static func release(_ holder: ObjectIdentifier) {
        defer { playbackChanged() }
        running[holder] = nil
        activated.remove(holder)
        guard holders.remove(holder) != nil, holders.isEmpty, captures.isEmpty, !inCall else { return }
        // A boundary at which nothing may run: speech takes its configuration, or gives it up.
        if !speeches.isEmpty || spoken != nil { return syncSpeechBoundary() }
        try? applyTarget(deriveTarget(for: .reconcile()))
    }

    /// `holder` stops itself when the owner asks and it has nothing to play
    /// (the sound arm's engine): `stop` answers whether it let its hold go.
    package static func stopsWhenIdle(_ holder: ObjectIdentifier, _ stop: @escaping () -> Bool) { idlers[holder] = stop }
    package static func forgetIdle(_ holder: ObjectIdentifier) { idlers[holder] = nil }

    /// A media player exists, muted or not. It is made before it plays.
    package static func playerCame(_ player: ObjectIdentifier) {
        players.insert(player)
        prepareForOutput()
    }
    /// A media player is gone; with no player and no holder left, a
    /// playback app's session is given up unless a claim keeps it.
    package static func playerWent(_ player: ObjectIdentifier) {
        guard players.remove(player) != nil else { return }
        if !speeches.isEmpty || spoken != nil { return syncSpeechBoundary() }
        guard holders.isEmpty, players.isEmpty, captures.isEmpty, speeches.isEmpty, !inCall else { return }
        try? applyTarget(deriveTarget(for: .reconcile()))
    }

    /// A queue's speech claim (LLP 1133.012 D4) of `type`, one of
    /// `spokenTypes`. 0 when the session would not activate (a call).
    package static func claimSpeech(type: String, events: @escaping (UInt32) -> Void) -> UInt64 {
        defer { playbackChanged() }
        observe()
        nextCapture += 1
        let id = nextCapture
        speeches[id] = Speech(type: type, events: events)
        do { try syncSpeechBoundaryThrowing() } catch {
            speeches[id] = nil
            try? applyTarget(deriveTarget(for: .reconcile(askIdlers: true, deactivateIdleAmbient: true)))
            return 0
        }
        return id
    }

    /// A speech claim ends: with none left and nothing else running, the
    /// session is given up and other apps' audio returns.
    package static func releaseSpeech(_ id: UInt64) {
        defer { playbackChanged() }
        guard speeches.removeValue(forKey: id) != nil else { return }
        syncSpeechBoundary()
    }

    /// Whether `id` is a speech claim (the claim and release hatches take both kinds).
    package static func isSpeech(_ id: UInt64) -> Bool { speeches[id] != nil }

    /// The strongest spoken type held, if any.
    private static var strongestSpeech: String? {
        speeches.values.compactMap { spokenTypes.firstIndex(of: $0.type) }.max().map { spokenTypes[$0] }
    }

    /// What the session takes for a spoken type (D4's table).
    static func speechConfiguration(_ type: String) -> (AVAudioSession.Mode, AVAudioSession.CategoryOptions) {
        switch type {
        case "transient": (.voicePrompt, [.duckOthers, .interruptSpokenAudioAndMixWithOthers])
        case "playback": (.spokenAudio, [])
        default: (.default, [])
        }
    }

    /// Whether I/O other than speech runs: a capture, a live player, or a
    /// holder that would not stop. Idle holders are asked to stop first.
    private static var othersRun: Bool {
        if !captures.isEmpty || !players.isEmpty { return true }
        for (holder, stop) in idlers where holders.contains(holder) { _ = stop() }
        return !holders.isEmpty
    }

    private static func syncSpeechBoundary() {
        do { try syncSpeechBoundaryThrowing() } catch {}
    }

    /// Applies the speech boundary derived from live claims while guarding against
    /// re-entrant `release` calls from `stopsWhenIdle`.
    private static func syncSpeechBoundaryThrowing() throws {
        guard !composing, !inCall else { return }
        composing = true
        defer { composing = false }
        guard captures.isEmpty else { return }
        try applyTarget(deriveTarget(for: .reconcile(askIdlers: true, deactivateIdleAmbient: true)))
    }

    /// Which session transition is deriving the target configuration and activity from claims.
    private enum SyncKind {
        /// Normal active reconciliation (`hold`, `release`, `playerWent`, speech boundaries, capture start/release, resume).
        case reconcile(askIdlers: Bool = false, deactivateIdleAmbient: Bool = false)
        /// Configure the call's category without activating (`claimCall`).
        case configureCall
        /// Restore configuration after a call ends without activating (`restoreAfterCall`).
        case restoreAfterCall
        /// Restore owning claim configuration after `mediaServicesWereReset` without activating.
        case reset
        /// Resting preparation for output before any claim (`prepareForOutput`).
        case prepare
    }

    /// The desired `AVAudioSession` state derived from claims by `deriveTarget(for:)`.
    private struct SessionTarget {
        enum Activity { case keep, activate, deactivate }
        var configuration: Configuration?
        var spoken: String?
        var updatesSpoken = false
        var activity: Activity = .keep
    }

    /// Single source of truth deriving the target configuration, `spoken` state, and activation
    /// action from live claims (`calls`, `captures`, `speeches`, `holders`, `players`).
    private static func deriveTarget(for kind: SyncKind) -> SessionTarget? {
        switch kind {
        case .prepare:
            guard !ExactEnv.agentFreezes, unclaimed, spoken == nil else { return nil }
            return SessionTarget(configuration: resting, activity: .keep)

        case .configureCall:
            guard let callMode else { return nil }
            return SessionTarget(configuration: .init(category: .playAndRecord, mode: callMode, options: [.allowBluetoothHFP]),
                                 spoken: nil, updatesSpoken: true, activity: .keep)

        case .reset:
            if inCall {
                guard let callMode else { return nil }
                return SessionTarget(configuration: .init(category: .playAndRecord, mode: callMode, options: [.allowBluetoothHFP]),
                                     activity: .keep)
            }
            if let claim = configuring {
                return SessionTarget(configuration: .init(category: .playAndRecord, mode: claim.mode, options: claim.options),
                                     activity: .keep)
            }
            if let type = spoken {
                let (mode, options) = speechConfiguration(type)
                return SessionTarget(configuration: .init(category: .playback, mode: mode, options: options), activity: .keep)
            }
            return nil

        case .restoreAfterCall:
            if !captures.isEmpty, let claim = configuring {
                return SessionTarget(configuration: .init(category: .playAndRecord, mode: claim.mode, options: claim.options),
                                     spoken: nil, updatesSpoken: true, activity: .keep)
            }
            if let type = strongestSpeech, holders.isEmpty, players.isEmpty {
                let (mode, options) = speechConfiguration(type)
                return SessionTarget(configuration: .init(category: .playback, mode: mode, options: options),
                                     spoken: type, updatesSpoken: true, activity: .keep)
            }
            return SessionTarget(configuration: holders.isEmpty ? resting : configuration,
                                 spoken: nil, updatesSpoken: true, activity: .keep)

        case .reconcile(let askIdlers, let deactivateIdleAmbient):
            guard !inCall else { return nil }
            if !captures.isEmpty, let claim = configuring {
                return SessionTarget(configuration: .init(category: .playAndRecord, mode: claim.mode, options: claim.options),
                                     spoken: nil, updatesSpoken: true, activity: .activate)
            }
            if !speeches.isEmpty || spoken != nil {
                let want = strongestSpeech
                if want == spoken {
                    guard let want else { return nil }
                    let (mode, options) = speechConfiguration(want)
                    return SessionTarget(configuration: .init(category: .playback, mode: mode, options: options), activity: .activate)
                }
                let otherIO = askIdlers ? othersRun : (!players.isEmpty || !holders.isEmpty)
                if !otherIO {
                    if let want {
                        let (mode, options) = speechConfiguration(want)
                        return SessionTarget(configuration: .init(category: .playback, mode: mode, options: options),
                                             spoken: want, updatesSpoken: true, activity: .activate)
                    }
                    return SessionTarget(configuration: resting, spoken: nil, updatesSpoken: true, activity: .deactivate)
                }
                if !holders.isEmpty, spoken == nil {
                    return SessionTarget(configuration: configuration, activity: .activate)
                }
                if want != nil {
                    return SessionTarget(configuration: nil, activity: .activate)
                }
                if !holders.isEmpty, let type = spoken {
                    let (mode, options) = speechConfiguration(type)
                    return SessionTarget(configuration: .init(category: .playback, mode: mode, options: options), activity: .activate)
                }
                return nil
            }
            if !holders.isEmpty {
                return SessionTarget(configuration: configuration, activity: .activate)
            }
            guard deactivateIdleAmbient || configuration.category != .ambient else { return nil }
            return SessionTarget(configuration: resting, activity: players.isEmpty ? .deactivate : .keep)
        }
    }

    /// Must run on `queue`. Applies `configuration` if not already confirmed applied, updating
    /// `backend.applied` strictly after `setCategory` succeeds (or readback matches).
    private static func performApply(_ configuration: Configuration) throws {
        guard backend.applied != configuration else { return }
        if backend.applied == nil {
            // Ambient mixes inherently; its implicit mix bit is not an app option.
            let category = session.category
            let options = category == .ambient ? session.categoryOptions.subtracting(.mixWithOthers) : session.categoryOptions
            if category == configuration.category, options == configuration.options, session.mode == configuration.mode {
                backend.applied = configuration
                return
            }
        }
        do {
            try session.setCategory(configuration.category, mode: configuration.mode, options: configuration.options)
            backend.applied = configuration
        } catch {
            // A failed setter leaves no configuration we can safely reuse.
            backend.applied = nil
            throw error
        }
    }

    /// Must run on `queue`. Activates the session if not already confirmed active under `backend.applied`,
    /// updating `backend.active` and `backend.activatedConfiguration` strictly after `setActive(true)` succeeds.
    private static func performActivate() throws {
        guard !backend.active || backend.activatedConfiguration != backend.applied else { return }
        do {
            try session.setActive(true, options: [])
            backend.active = true
            backend.activatedConfiguration = backend.applied
        } catch {
            backend.active = false
            backend.activatedConfiguration = nil
            throw error
        }
    }

    /// Must run on `queue`. Even a failed deactivation can leave the session inactive (`isBusy`):
    /// https://developer.apple.com/documentation/avfaudio/avaudiosession/setactive(_:options:)
    private static func performDeactivate() {
        try? session.setActive(false, options: .notifyOthersOnDeactivation)
        backend.active = false
        backend.activatedConfiguration = nil
    }

    /// Executes `target` synchronously on `queue` and publishes the confirmed backend snapshot to main.
    private static func applyTarget(_ target: SessionTarget?) throws {
        guard let target else { return }
        if target.configuration != nil { observe() }
        if target.activity == .activate, let failure = nextHoldFailure {
            nextHoldFailure = nil
            throw failure
        }
        generation &+= 1
        var thrown: Error?
        let snapshot: BackendState = queue.sync {
            do {
                if let config = target.configuration {
                    try performApply(config)
                }
                switch target.activity {
                case .keep: break
                case .activate: try performActivate()
                case .deactivate: performDeactivate()
                }
            } catch {
                thrown = error
            }
            return backend
        }
        published = snapshot
        if let thrown {
            if !snapshot.active { activated.removeAll() }
            throw thrown
        }
        if target.updatesSpoken { spoken = target.spoken }
        switch target.activity {
        case .activate: activated = holders
        case .deactivate: activated.removeAll()
        case .keep: break
        }
    }

    /// Serializes a cache/activity invalidation through `queue` and bumps `generation` so no
    /// in-flight deferred activation can overwrite the invalidated state.
    private static func invalidateBackend(clearApplied: Bool, clearActive: Bool) {
        generation &+= 1
        let snapshot: BackendState = queue.sync {
            if clearApplied { backend.applied = nil }
            if clearActive {
                backend.active = false
                backend.activatedConfiguration = nil
            }
            return backend
        }
        published = snapshot
        if clearActive { activated.removeAll() }
    }

    /// A capture claims the session (LLP 1133.009 D7): `.playAndRecord`
    /// from the first claim, activated. 0 when the session would not
    /// activate (a call), and then nothing is held. A `deferred` claim
    /// returns before the session changes (file doc): it hears 5 once the
    /// session is active, or 6 and `failure` when it would not activate.
    package static func claimCapture(mode: AVAudioSession.Mode, options: AVAudioSession.CategoryOptions, background: Bool,
                                     deferred: Bool = false,
                                     failure: @escaping (Error) -> Void = { _ in },
                                     events: @escaping (UInt32) -> Void) -> UInt64 {
        defer { playbackChanged() }
        observe()
        let claim = Capture(mode: mode, options: options, background: background, events: events)
        let id = nextCapture + 1
        var startedDeferred = false
        if captures.isEmpty {
            if !inCall {
                if deferred {
                    if let held = nextHoldFailure {
                        nextHoldFailure = nil
                        failure(held)
                        restoreAfterCaptures()
                        return 0
                    }
                    configuring = claim
                    nextCapture = id
                    captures[id] = claim
                    guard let target = deriveTarget(for: .reconcile()), let want = target.configuration else {
                        captures[id] = nil
                        configuring = nil
                        return 0
                    }
                    let token = DeferredActivation()
                    pendingActivation = token
                    generation &+= 1
                    let gen = generation
                    startedDeferred = true
                    queue.async {
                        if token.isCancelled {
                            DispatchQueue.main.async {
                                if pendingActivation === token { pendingActivation = nil }
                                if captures[id] != nil { events(5) }
                            }
                            return
                        }
                        var caught: Error?
                        do {
                            try performApply(want)
                            try performActivate()
                        } catch {
                            token.markFailed()
                            caught = error
                        }
                        let snapshot = backend
                        DispatchQueue.main.async {
                            if pendingActivation === token { pendingActivation = nil }
                            if let caught {
                                if generation == gen {
                                    published = snapshot
                                    if !snapshot.active { activated.removeAll() }
                                }
                                failure(caught)
                                if captures[id] != nil { events(6) }
                            } else {
                                if generation == gen {
                                    published = snapshot
                                    spoken = nil
                                    activated = holders
                                }
                                if captures[id] != nil { events(5) }
                            }
                            playbackChanged()
                        }
                    }
                } else {
                    configuring = claim
                    captures[id] = claim
                    do {
                        try applyTarget(deriveTarget(for: .reconcile()))
                    } catch {
                        captures[id] = nil
                        configuring = nil
                        failure(error)
                        restoreAfterCaptures()
                        return 0
                    }
                }
            } else {
                configuring = claim
            }
        }
        if !startedDeferred {
            nextCapture = id
            captures[id] = claim
            if deferred {
                // After every change queued so far, so a claim joining one still activating hears the outcome once settled.
                let token = pendingActivation
                let duringCall = inCall
                queue.async {
                    let ok = duringCall || (!(token?.isFailed ?? false) && backend.active)
                    DispatchQueue.main.async {
                        guard captures[id] != nil else { return }
                        events(ok ? 5 : 6)
                    }
                }
            }
        }
        return id
    }

    /// A capture's claim ends; with none left the session goes back to what
    /// the app's sound wants.
    package static func releaseCapture(_ id: UInt64) {
        defer { playbackChanged() }
        guard captures.removeValue(forKey: id) != nil, captures.isEmpty else { return }
        configuring = nil
        pendingActivation?.cancel()
        pendingActivation = nil
        restoreAfterCaptures()
    }

    /// The configuration the app's own sound wants, or the session given up.
    private static func restoreAfterCaptures() {
        guard !inCall else { return }
        if !speeches.isEmpty, holders.isEmpty { return syncSpeechBoundary() }
        try? applyTarget(deriveTarget(for: .reconcile(deactivateIdleAmbient: true)))
    }

    /// A call's claim (file doc): the call's category and mode, set now and
    /// not activated. Every claim made meanwhile hears the session's events.
    package static func claimCall(video: Bool, events: @escaping (UInt32) -> Void) -> UInt64 {
        defer { playbackChanged() }
        observe()
        if calls.isEmpty {
            callMode = video ? .videoChat : .voiceChat
            spoken = nil
            pendingActivation?.cancel()
            pendingActivation = nil
            try? applyTarget(deriveTarget(for: .configureCall))
        }
        nextCapture += 1
        calls.insert(nextCapture)
        callEvents[nextCapture] = events
        return nextCapture
    }
    nonisolated(unsafe) private static var callEvents: [UInt64: (UInt32) -> Void] = [:]

    /// Whether `id` is a call's claim.
    package static func isCall(_ id: UInt64) -> Bool { calls.contains(id) }

    /// A call's claim ends. With none left, the app's own configuration
    /// comes back now only if the session is already inactive; else at
    /// `callActivated(false)`.
    package static func releaseCall(_ id: UInt64) {
        defer { playbackChanged() }
        guard calls.remove(id) != nil else { return }
        callEvents[id] = nil
        if calls.isEmpty && !callActive { restoreAfterCall() }
    }

    /// The host calls carrier reports whether any call is alive (ringing,
    /// dialing, connecting, connected, or held) so `PageFacts.frozen` stays
    /// false throughout the call lifecycle (LLP 1133.033 D12).
    package static func setCallAlive(_ alive: Bool) {
        guard callAlive != alive else { return }
        callAlive = alive
        playbackChanged()
    }

    /// The system activated (`provider(_:didActivate:)`) or deactivated the
    /// calls' session: every claim hears it, as an interruption's end (2) or
    /// beginning (1) would tell it.
    package static func callActivated(_ active: Bool) {
        defer { playbackChanged() }
        callActive = active
        invalidateBackend(clearApplied: false, clearActive: true)
        tell(active ? 2 : 1)
        for e in Array(callEvents.values) { e(active ? 2 : 1) }
        if !active && calls.isEmpty { restoreAfterCall() }
    }

    /// The app's category and options back, without activating: activation waits for
    /// the app's next sound or an interruption's end (D10).
    private static func restoreAfterCall() {
        callMode = nil
        spoken = nil
        try? applyTarget(deriveTarget(for: .restoreAfterCall))
    }

    /// For tests: nothing held, no player, no capture, the category back to ambient.
    static func reset() {
        pendingActivation?.cancel()
        pendingActivation = nil
        generation &+= 1
        activated.removeAll()
        running.removeAll()
        backgroundCheck?.cancel()
        backgroundCheck = nil
        defer { playbackChanged() }
        holders.removeAll()
        players.removeAll()
        captures.removeAll()
        calls.removeAll()
        callEvents.removeAll()
        callActive = false
        callAlive = false
        callMode = nil
        configuring = nil
        speeches.removeAll()
        spoken = nil
        idlers.removeAll()
        listeners.removeAll()
        nextHoldFailure = nil
        queue.sync {
            try? session.setCategory(.ambient, mode: .default, options: [])
            backend = BackendState()
        }
        published = BackendState()
    }

    private static func tell(_ event: UInt32) {
        for claim in Array(captures.values) { claim.events(event) }
        for claim in Array(speeches.values) { claim.events(event) }
    }

    /// What a holder of sound hears of the session (D7): the owner observes
    /// once for the process and tells each, before the claims.
    package enum Heard {
        /// Canvas output stops before the background page commit reads eligibility.
        case background
        /// An interruption began, or ended with or without the system's recommendation to resume.
        case interruption(began: Bool, resume: Bool)
        /// The app became active, and whether another app's primary audio plays.
        case appActive(othersPlaying: Bool)
        /// The media services were reset.
        case reset
    }
    nonisolated(unsafe) private static var listeners: [ObjectIdentifier: (Heard) -> Void] = [:]

    /// `holder` hears the session's events, through `hear`, from now on.
    package static func listen(_ holder: ObjectIdentifier, _ hear: @escaping (Heard) -> Void) {
        observe()
        listeners[holder] = hear
    }

    private static func heard(_ event: Heard) { for hear in Array(listeners.values) { hear(event) } }

    static func enteredBackground() {
        backgrounding = true
        heard(.background)
        backgrounding = false
        playbackChanged()
    }

    /// An interruption began (the session was deactivated by the system).
    static func interrupted() {
        invalidateBackend(clearApplied: false, clearActive: true)
        defer { playbackChanged() }
        heard(.interruption(began: true, resume: false))
        tell(1)
    }

    /// An interruption ended. The session is taken back only with
    /// `shouldResume`: without it the person started other audio, and the
    /// next want activates the session instead; a capture's tracks hear the
    /// end either way, and its recorders stay paused for the app (D8).
    private static func resumable(_ resume: Bool) {
        defer { playbackChanged() }
        if resume, !holders.isEmpty || !captures.isEmpty {
            try? applyTarget(deriveTarget(for: .reconcile()))
        }
        heard(.interruption(began: false, resume: resume))
        tell(2)
    }

    /// The process's observers, on the main queue. From iOS 27 an
    /// interruption is the session's life cycle: `didBecomeInactive` from
    /// the system and the `resumptionRecommendation` that follows, which
    /// replace the interruption notification
    /// ([AVAudioSession](https://developer.apple.com/documentation/avfaudio/avaudiosession)).
    /// A media-services reset restores the owning call, capture or speech
    /// configuration, or the resting one for a live player, without activating (D7).
    private static func observe() {
        guard observers.isEmpty else { return }
        func add(_ name: Notification.Name, _ body: @escaping @Sendable (Notification) -> Void) {
            observers.append(notifications.addObserver(forName: name, object: nil, queue: .main, using: body))
        }
        if #available(iOS 27, tvOS 27, *) {
            add(AVAudioSession.didBecomeInactiveNotification) { note in
                // The app's own deactivation is not an interruption.
                let context = note.userInfo?[AVAudioSession.deactivationContextKey] as? AVAudioSession.DeactivationContext
                if context?.source == .system { interrupted() }
            }
            add(AVAudioSession.resumptionRecommendationNotification) { note in
                let context = note.userInfo?[AVAudioSession.resumptionContextKey] as? AVAudioSession.ResumptionContext
                resumable(context?.recommendation == .shouldResume)
            }
        } else {
            add(AVAudioSession.interruptionNotification) { note in
                guard let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
                      let type = AVAudioSession.InterruptionType(rawValue: raw) else { return }
                if type == .began { return interrupted() }
                resumable(AVAudioSession.InterruptionOptions(rawValue: note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0).contains(.shouldResume))
            }
        }
        for name in [UIApplication.didEnterBackgroundNotification, UIApplication.willEnterForegroundNotification] {
            add(name) { _ in
                AppBackground.heard(name)
                playbackChanged()
            }
        }
        add(UIApplication.didBecomeActiveNotification) { _ in
            heard(.appActive(othersPlaying: session.secondaryAudioShouldBeSilencedHint))
        }
        add(AVAudioSession.mediaServicesWereResetNotification) { _ in
            invalidateBackend(clearApplied: true, clearActive: true)
            defer { playbackChanged() }
            if speeches.isEmpty, holders.isEmpty { spoken = nil }
            try? applyTarget(deriveTarget(for: .reset))
            heard(.reset)
            tell(3)
            if !players.isEmpty, !ExactEnv.agentFreezes, unclaimed { spoken = nil; prepareForOutput() }
        }
        add(AVAudioSession.routeChangeNotification) { _ in tell(4) }
    }
}
#endif
