#if os(iOS)
import AVFoundation
import XCTest
@testable import ExactAudioHost
@testable import ExactKit

final class AudioSessionStateIOSTests: XCTestCase {
    private final class FakeSession: AudioSessionBackend {
        var calls: [String] = []
        var failure: String?
        var offMainCalls: [String] = []
        var onCall: ((String) -> Void)?
        struct Failure: Error {}
        private func called(_ name: String) throws {
            onCall?(name)
            calls.append(name)
            if !Thread.isMainThread { offMainCalls.append(name) }
            if failure == name { failure = nil; throw Failure() }
        }
        var storedCategory: AVAudioSession.Category = .ambient
        var storedMode: AVAudioSession.Mode = .default
        var storedOptions: AVAudioSession.CategoryOptions = [.mixWithOthers]
        var category: AVAudioSession.Category { calls.append("category"); return storedCategory }
        var categoryOptions: AVAudioSession.CategoryOptions { calls.append("options"); return storedOptions }
        var mode: AVAudioSession.Mode { calls.append("mode"); return storedMode }
        var secondaryAudioShouldBeSilencedHint: Bool { calls.append("silenced"); return false }
        func setCategory(_ category: AVAudioSession.Category, mode: AVAudioSession.Mode,
                         options: AVAudioSession.CategoryOptions) throws {
            try called("configure")
            storedCategory = category; storedMode = mode; storedOptions = options
        }
        func setActive(_ active: Bool, options: AVAudioSession.SetActiveOptions) throws {
            try called(active ? "activate" : "deactivate")
        }
    }

    private var savedConfiguration = AudioSession.configuration
    private var savedSession = AudioSession.session
    private var savedNotifications = AudioSession.notifications
    private var fake = FakeSession()

    override func setUp() {
        super.setUp()
        savedConfiguration = AudioSession.configuration
        savedSession = AudioSession.session
        savedNotifications = AudioSession.notifications
        fake = FakeSession()
        AudioSession.session = fake
        AudioSession.reset()
        fake.calls = []
    }

    override func tearDown() {
        AudioSession.reset()
        AudioSession.notifications = savedNotifications
        AudioSession.session = savedSession
        AudioSession.configuration = savedConfiguration
        super.tearDown()
    }

    func testJoiningAnActiveSessionMakesNoSessionCalls() throws {
        let first = NSObject(), next = NSObject()
        for value in ["ambient", "playback", "playback-mix"] {
            AudioSession.reset()
            AudioSession.configuration = .init(value)
            try AudioSession.hold(ObjectIdentifier(first))
            fake.calls = []
            try AudioSession.hold(ObjectIdentifier(next))
            try AudioSession.hold(ObjectIdentifier(next))
            AudioSession.release(ObjectIdentifier(first))
            XCTAssertEqual(fake.calls, [], value)
        }
    }

    func testAConfigurationChangeAppliesAndActivatesOnce() throws {
        let holder = NSObject()
        AudioSession.configuration = .init("playback")
        try AudioSession.hold(ObjectIdentifier(holder))
        fake.calls = []
        AudioSession.configuration = .init("playback-mix")
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, ["configure", "activate"])
        XCTAssertEqual(fake.storedOptions, [.mixWithOthers])
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, [])
    }

    func testReleaseAndInterruptionRequireActivationAgain() throws {
        let holder = NSObject()
        AudioSession.configuration = .init("playback-mix")
        try AudioSession.hold(ObjectIdentifier(holder))
        fake.calls = []
        AudioSession.release(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, ["deactivate"])
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, ["activate"])
        AudioSession.interrupted()
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, ["activate"])
    }

    func testAMutedPlayerDelaysDeactivation() throws {
        let holder = NSObject()
        AudioSession.configuration = .init("playback-mix")
        AudioSession.playerCame(ObjectIdentifier(holder))
        try AudioSession.hold(ObjectIdentifier(holder))
        fake.calls = []
        AudioSession.release(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, [])
        AudioSession.playerWent(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, ["deactivate"])
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, ["activate"])
    }

    func testHoldersJoinCaptureAndSpeechWithoutSessionCalls() throws {
        let holder = NSObject()
        AudioSession.configuration = .init("playback-mix")
        let capture = AudioSession.claimCapture(mode: .measurement, options: [.defaultToSpeaker], background: false) { _ in }
        XCTAssertNotEqual(capture, 0)
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, [])
        AudioSession.releaseCapture(capture)
        XCTAssertEqual(fake.storedCategory, .playback)
        XCTAssertEqual(fake.storedMode, .default)
        XCTAssertEqual(fake.storedOptions, [.mixWithOthers])
        AudioSession.release(ObjectIdentifier(holder))
        let speech = AudioSession.claimSpeech(type: "transient") { _ in }
        XCTAssertNotEqual(speech, 0)
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, [])
        XCTAssertEqual(fake.storedMode, .voicePrompt)
        AudioSession.release(ObjectIdentifier(holder))
        AudioSession.releaseSpeech(speech)
        XCTAssertEqual(fake.calls, ["configure", "deactivate"])
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, ["activate"])
        XCTAssertEqual(fake.storedMode, .default)
    }

    func testAnIdleCaptureReleaseRequiresActivationForTheNextHolder() throws {
        let holder = NSObject()
        AudioSession.configuration = .init("playback-mix")
        let capture = AudioSession.claimCapture(mode: .default, options: [], background: false) { _ in }
        XCTAssertNotEqual(capture, 0)
        AudioSession.releaseCapture(capture)
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, ["activate"])
    }

    func testCallsKeepActivationWithTheSystemAndRestoreBeforeTheNextHold() throws {
        let holder = NSObject()
        AudioSession.configuration = .init("playback-mix")
        try AudioSession.hold(ObjectIdentifier(holder))
        let call = AudioSession.claimCall(video: true) { _ in }
        AudioSession.callActivated(true)
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        AudioSession.releaseCall(call)
        XCTAssertEqual(fake.calls, [])
        AudioSession.callActivated(false)
        XCTAssertEqual(fake.calls, ["configure"])
        XCTAssertEqual(fake.storedMode, .default)
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, ["activate"])
    }

    func testMediaResetInvalidatesConfigurationAndRouteChangesKeepIt() throws {
        let holder = NSObject()
        AudioSession.configuration = .init("playback")
        try AudioSession.hold(ObjectIdentifier(holder))
        fake.calls = []
        NotificationCenter.default.post(name: AVAudioSession.routeChangeNotification, object: nil)
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, [])
        fake.storedCategory = .soloAmbient
        NotificationCenter.default.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        XCTAssertFalse(fake.calls.contains("activate"))
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.storedCategory, .playback)
        XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure", "activate"])
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, [])
    }

    func testResetRestoresCaptureAndSpeechWithoutActivation() throws {
        let holder = NSObject()
        for capture in [true, false] {
            AudioSession.reset()
            let claim = capture
                ? AudioSession.claimCapture(mode: .measurement, options: [.defaultToSpeaker], background: false) { _ in }
                : AudioSession.claimSpeech(type: "transient") { _ in }
            XCTAssertNotEqual(claim, 0)
            fake.storedCategory = .soloAmbient
            fake.storedMode = .default
            fake.storedOptions = []
            fake.calls = []
            NotificationCenter.default.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
            XCTAssertEqual(fake.storedCategory, capture ? .playAndRecord : .playback)
            XCTAssertEqual(fake.storedMode, capture ? .measurement : .voicePrompt)
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"])
            fake.calls = []
            try AudioSession.hold(ObjectIdentifier(holder))
            XCTAssertEqual(fake.calls, ["activate"])
            fake.calls = []
            try AudioSession.hold(ObjectIdentifier(holder))
            XCTAssertEqual(fake.calls, [])
        }
    }

    func testFailedSessionOperationsAreRetried() throws {
        let holder = NSObject()
        AudioSession.configuration = .init("playback-mix")
        fake.failure = "configure"
        XCTAssertThrowsError(try AudioSession.hold(ObjectIdentifier(holder)))
        XCTAssertFalse(fake.calls.contains("activate"))
        fake.failure = "activate"
        XCTAssertThrowsError(try AudioSession.hold(ObjectIdentifier(holder)))
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, ["activate"])
        // A deactivation can make the session inactive even when it throws isBusy.
        fake.failure = "deactivate"
        AudioSession.release(ObjectIdentifier(holder))
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, ["activate"])
    }

    func testADeferredCaptureClaimChangesTheSessionOffTheMainThread() {
        let gate = DispatchSemaphore(value: 0)
        let entered = DispatchSemaphore(value: 0)
        fake.onCall = { name in
            if name == "configure" { entered.signal(); _ = gate.wait(timeout: .now() + 5) }
        }
        var heard: [UInt32] = []
        let active = expectation(description: "deferred claim heard active")
        let id = AudioSession.claimCapture(mode: .measurement, options: [.defaultToSpeaker], background: false, deferred: true) { code in
            XCTAssertTrue(Thread.isMainThread)
            heard.append(code)
            if code == 5 { active.fulfill() }
        }
        XCTAssertNotEqual(id, 0)
        XCTAssertEqual(heard, [], "claim returns before the session changes")
        XCTAssertEqual(entered.wait(timeout: .now() + 5), .success)
        fake.onCall = nil
        gate.signal()
        wait(for: [active], timeout: 5)
        XCTAssertEqual(heard, [5])
        XCTAssertEqual(fake.offMainCalls.filter { $0 == "configure" || $0 == "activate" }, ["configure", "activate"])
        AudioSession.releaseCapture(id)
    }

    func testADeferredClaimTheSessionRefusesHearsSix() {
        fake.failure = "activate"
        var failures = 0
        var firstHeard: [UInt32] = [], secondHeard: [UInt32] = []
        let bothRefused = expectation(description: "both deferred claims heard refused")
        bothRefused.expectedFulfillmentCount = 2
        let first = AudioSession.claimCapture(mode: .measurement, options: [.defaultToSpeaker], background: false, deferred: true,
                                              failure: { _ in failures += 1 }) { code in
            firstHeard.append(code)
            if code == 6 { bothRefused.fulfill() }
        }
        let second = AudioSession.claimCapture(mode: .measurement, options: [.defaultToSpeaker], background: false, deferred: true) { code in
            secondHeard.append(code)
            if code == 6 { bothRefused.fulfill() }
        }
        wait(for: [bothRefused], timeout: 5)
        XCTAssertEqual(failures, 1)
        XCTAssertEqual(firstHeard, [6])
        XCTAssertEqual(secondHeard, [6], "a claim joining a failing deferred activation also hears 6, not 5")
        AudioSession.releaseCapture(first)
        AudioSession.releaseCapture(second)
    }

    func testPlayerPreparationObservesResetSoHoldConfiguresBeforeActivating() throws {
        let player = NSObject(), holder = NSObject()
        for value in ["ambient", "playback-mix"] {
            // Player comes and leaves before any claim: reset clears the cached
            // resting configuration so the next hold sets the category before activating.
            AudioSession.reset()
            AudioSession.configuration = .init(value)
            let notifications = NotificationCenter()
            AudioSession.notifications = notifications
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            AudioSession.playerCame(ObjectIdentifier(player))
            XCTAssertEqual(fake.storedCategory, AudioSession.resting.category, value)
            AudioSession.playerWent(ObjectIdentifier(player))
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            fake.calls = []
            notifications.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
            XCTAssertEqual(fake.calls, [], "\(value): with no live player, reset touches nothing")
            try AudioSession.hold(ObjectIdentifier(holder))
            XCTAssertEqual(fake.storedCategory, AudioSession.configuration.category, value)
            XCTAssertEqual(fake.storedOptions, AudioSession.configuration.options, value)
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure", "activate"], value)
            AudioSession.release(ObjectIdentifier(holder))

            // Player stays live and reset's resting apply fails: the cache is still
            // cleared, so hold sets the category before activating.
            AudioSession.reset()
            AudioSession.configuration = .init(value)
            let retryCenter = NotificationCenter()
            AudioSession.notifications = retryCenter
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            AudioSession.playerCame(ObjectIdentifier(player))
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            fake.failure = "configure"
            fake.calls = []
            retryCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
            XCTAssertEqual(fake.storedCategory, .soloAmbient, value)
            fake.calls = []
            try AudioSession.hold(ObjectIdentifier(holder))
            XCTAssertEqual(fake.storedCategory, AudioSession.configuration.category, value)
            XCTAssertEqual(fake.storedOptions, AudioSession.configuration.options, value)
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure", "activate"], value)
            AudioSession.release(ObjectIdentifier(holder))
            AudioSession.playerWent(ObjectIdentifier(player))
        }
    }

    func testALiveMutedPlayerRegainsTheRestingCategoryAfterAResetWithoutActivating() throws {
        let player = NSObject(), holder = NSObject()
        let cases: [(String, AVAudioSession.Category, AVAudioSession.CategoryOptions)] = [
            ("ambient", .ambient, []), ("playback", .ambient, []), ("playback-mix", .playback, [.mixWithOthers]),
        ]
        for (value, category, options) in cases {
            // Fresh session with only a muted player (no prior claim).
            AudioSession.reset()
            AudioSession.configuration = .init(value)
            let notifications = NotificationCenter()
            AudioSession.notifications = notifications
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            AudioSession.playerCame(ObjectIdentifier(player))
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            fake.calls = []
            notifications.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
            XCTAssertEqual(fake.storedCategory, category, value)
            XCTAssertEqual(fake.storedMode, .default, value)
            XCTAssertEqual(fake.storedOptions, options, value)
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"],
                           "\(value): reset restores resting without activating")

            // After a prior hold and release while the player stays live, reset still restores resting.
            fake.calls = []
            try AudioSession.hold(ObjectIdentifier(holder))
            XCTAssertEqual(fake.storedCategory, AudioSession.configuration.category, "\(value): hold after reset")
            XCTAssertEqual(fake.storedOptions, AudioSession.configuration.options, "\(value): hold after reset")
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" },
                           value == "playback" ? ["configure", "activate"] : ["activate"],
                           "\(value): hold upgrades only when resting differs from configuration")
            AudioSession.release(ObjectIdentifier(holder))
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            fake.calls = []
            notifications.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
            XCTAssertEqual(fake.storedCategory, category, "\(value): after release")
            XCTAssertEqual(fake.storedOptions, options, "\(value): after release")
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"],
                           "\(value): after release, reset restores resting without activating")
            AudioSession.playerWent(ObjectIdentifier(player))
        }

        // With an active holder alongside a live player, reset leaves configuration
        // to the next reconcile instead of applying resting.
        AudioSession.reset()
        AudioSession.configuration = .init("playback")
        let notifications = NotificationCenter()
        AudioSession.notifications = notifications
        AudioSession.playerCame(ObjectIdentifier(player))
        try AudioSession.hold(ObjectIdentifier(holder))
        fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
        fake.calls = []
        notifications.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        XCTAssertEqual(fake.calls, [], "with a holder remaining, reset does not apply resting")
        XCTAssertEqual(fake.storedCategory, .soloAmbient)
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.storedCategory, .playback)
        XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure", "activate"])
        AudioSession.release(ObjectIdentifier(holder))
        AudioSession.playerWent(ObjectIdentifier(player))
    }

    func testResetRestoresRestingWhenAListenerReleasesTheLastHold() throws {
        let player = NSObject(), sound = NSObject(), other = NSObject()
        let cases: [(String, AVAudioSession.Category, AVAudioSession.CategoryOptions)] = [
            ("ambient", .ambient, []), ("playback", .ambient, []), ("playback-mix", .playback, [.mixWithOthers]),
        ]
        for (value, category, options) in cases {
            AudioSession.reset()
            AudioSession.configuration = .init(value)
            let notifications = NotificationCenter()
            AudioSession.notifications = notifications
            AudioSession.playerCame(ObjectIdentifier(player))
            AudioSession.listen(ObjectIdentifier(sound)) { event in
                if case .reset = event { AudioSession.release(ObjectIdentifier(sound)) }
            }
            try AudioSession.hold(ObjectIdentifier(sound))
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            fake.calls = []
            notifications.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
            XCTAssertEqual(fake.storedCategory, category, value)
            XCTAssertEqual(fake.storedMode, .default, value)
            XCTAssertEqual(fake.storedOptions, options, value)
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"],
                           "\(value): reset restores resting without activating after the listener releases the last hold")
            AudioSession.playerWent(ObjectIdentifier(player))
        }

        // If another holder remains after the listener releases its hold, reset still leaves
        // configuration to the next reconcile instead of applying resting.
        AudioSession.reset()
        AudioSession.configuration = .init("ambient")
        let notifications = NotificationCenter()
        AudioSession.notifications = notifications
        AudioSession.playerCame(ObjectIdentifier(player))
        AudioSession.listen(ObjectIdentifier(sound)) { event in
            if case .reset = event { AudioSession.release(ObjectIdentifier(sound)) }
        }
        try AudioSession.hold(ObjectIdentifier(sound))
        try AudioSession.hold(ObjectIdentifier(other))
        fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
        fake.calls = []
        notifications.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        XCTAssertEqual(fake.calls, [], "with another holder still held, reset does not apply resting")
        XCTAssertEqual(fake.storedCategory, .soloAmbient)
        try AudioSession.hold(ObjectIdentifier(other))
        XCTAssertEqual(fake.storedCategory, .ambient)
        XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure", "activate"])
        AudioSession.release(ObjectIdentifier(other))
        AudioSession.playerWent(ObjectIdentifier(player))
    }

    func testResetWithALivePlayerRespectsADeferredSpeechClaim() throws {
        let player = NSObject()
        let cases: [(String, AVAudioSession.Category, AVAudioSession.CategoryOptions)] = [
            ("ambient", .ambient, []), ("playback", .ambient, []), ("playback-mix", .playback, [.mixWithOthers]),
        ]
        for (value, category, options) in cases {
            // A live player defers the speech claim's configuration (spoken == nil).
            // If the claimant retains its claim through reset, reset makes no category writes.
            AudioSession.reset()
            AudioSession.configuration = .init(value)
            let notifications = NotificationCenter()
            AudioSession.notifications = notifications
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            AudioSession.playerCame(ObjectIdentifier(player))
            var told: [UInt32] = []
            let speech = AudioSession.claimSpeech(type: "transient") { told.append($0) }
            XCTAssertNotEqual(speech, 0, value)
            XCTAssertNil(AudioSession.spoken, value)

            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            fake.calls = []
            notifications.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
            XCTAssertEqual(told, [3], value)
            XCTAssertNil(AudioSession.spoken, value)
            XCTAssertEqual(fake.calls, [], "\(value): retained deferred speech claim prevents resting writes on reset")
            XCTAssertEqual(fake.storedCategory, .soloAmbient, value)
            XCTAssertEqual(fake.storedMode, .default, value)
            XCTAssertEqual(fake.storedOptions, [], value)

            AudioSession.playerWent(ObjectIdentifier(player))
            XCTAssertEqual(AudioSession.spoken, "transient", value)
            XCTAssertEqual(fake.storedCategory, .playback, value)
            XCTAssertEqual(fake.storedMode, .voicePrompt, value)
            AudioSession.releaseSpeech(speech)

            // If the claimant releases its deferred speech claim on reset (as SpeechSynthesisModule
            // does), no claim remains and the live player regains resting without activating.
            AudioSession.reset()
            AudioSession.configuration = .init(value)
            let releaseCenter = NotificationCenter()
            AudioSession.notifications = releaseCenter
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            AudioSession.playerCame(ObjectIdentifier(player))
            var releasedClaim: UInt64 = 0
            releasedClaim = AudioSession.claimSpeech(type: "transient") { event in
                if event == 3 { AudioSession.releaseSpeech(releasedClaim) }
            }
            XCTAssertNotEqual(releasedClaim, 0, value)
            XCTAssertNil(AudioSession.spoken, value)

            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            fake.calls = []
            releaseCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
            XCTAssertEqual(fake.storedCategory, category, value)
            XCTAssertEqual(fake.storedMode, .default, value)
            XCTAssertEqual(fake.storedOptions, options, value)
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"],
                           "\(value): releasing a deferred speech claim on reset restores resting without activating")
            AudioSession.playerWent(ObjectIdentifier(player))
        }
    }

    func testResetWithALivePlayerClearsEndedSpeechAndRestoresResting() throws {
        let player = NSObject(), holder = NSObject(), sound = NSObject()
        let cases: [(String, AVAudioSession.Category, AVAudioSession.CategoryOptions)] = [
            ("ambient", .ambient, []), ("playback", .ambient, []), ("playback-mix", .playback, [.mixWithOthers]),
        ]
        for (value, category, options) in cases {
            // A running player kept `spoken == "playback"` after the speech claim ended.
            // A reset clears that dead spoken state and restores resting without activating.
            AudioSession.reset()
            AudioSession.configuration = .init(value)
            let notifications = NotificationCenter()
            AudioSession.notifications = notifications
            let speech = AudioSession.claimSpeech(type: "playback") { _ in }
            XCTAssertNotEqual(speech, 0, value)
            XCTAssertEqual(AudioSession.spoken, "playback", value)
            AudioSession.playerCame(ObjectIdentifier(player))
            AudioSession.releaseSpeech(speech)
            XCTAssertEqual(AudioSession.spoken, "playback", "\(value): player delays giving up before reset")

            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            fake.calls = []
            notifications.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
            XCTAssertNil(AudioSession.spoken, value)
            XCTAssertEqual(fake.storedCategory, category, value)
            XCTAssertEqual(fake.storedMode, .default, value)
            XCTAssertEqual(fake.storedOptions, options, value)
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"],
                           "\(value): reset restores resting without replaying dead speech or activating")

            fake.calls = []
            try AudioSession.hold(ObjectIdentifier(holder))
            XCTAssertEqual(fake.storedCategory, AudioSession.configuration.category, "\(value): hold after reset")
            XCTAssertEqual(fake.storedMode, .default, "\(value): hold after reset")
            XCTAssertEqual(fake.storedOptions, AudioSession.configuration.options, "\(value): hold after reset")
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" },
                           value == "playback" ? ["configure", "activate"] : ["activate"], value)
            AudioSession.release(ObjectIdentifier(holder))
            AudioSession.playerWent(ObjectIdentifier(player))

            // When an active speech claim releases itself during reset delivery (as SpeechSynthesis
            // does) while only a muted player remains, the player still regains resting without activating.
            AudioSession.reset()
            AudioSession.configuration = .init(value)
            let releaseCenter = NotificationCenter()
            AudioSession.notifications = releaseCenter
            var releasedClaim: UInt64 = 0
            releasedClaim = AudioSession.claimSpeech(type: "playback") { event in
                if event == 3 { AudioSession.releaseSpeech(releasedClaim) }
            }
            XCTAssertNotEqual(releasedClaim, 0, value)
            XCTAssertEqual(AudioSession.spoken, "playback", value)
            AudioSession.playerCame(ObjectIdentifier(player))

            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            fake.calls = []
            releaseCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
            XCTAssertNil(AudioSession.spoken, value)
            XCTAssertEqual(fake.storedCategory, category, value)
            XCTAssertEqual(fake.storedMode, .default, value)
            XCTAssertEqual(fake.storedOptions, options, value)
            XCTAssertFalse(fake.calls.contains("activate"), "\(value): reset never activates")
            AudioSession.playerWent(ObjectIdentifier(player))
        }

        // An active speech claim that stays held across reset keeps its spoken configuration
        // even with a live player.
        AudioSession.reset()
        AudioSession.configuration = .init("ambient")
        let keptCenter = NotificationCenter()
        AudioSession.notifications = keptCenter
        let keptSpeech = AudioSession.claimSpeech(type: "playback") { _ in }
        XCTAssertNotEqual(keptSpeech, 0)
        AudioSession.playerCame(ObjectIdentifier(player))
        fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
        fake.calls = []
        keptCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        XCTAssertEqual(AudioSession.spoken, "playback")
        XCTAssertEqual(fake.storedCategory, .playback)
        XCTAssertEqual(fake.storedMode, .spokenAudio)
        XCTAssertEqual(fake.storedOptions, [])
        XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"])
        AudioSession.releaseSpeech(keptSpeech)
        AudioSession.playerWent(ObjectIdentifier(player))

        // Dead speech alongside a live player and a listener holder that releases on reset:
        // once the listener releases the last hold, spoken clears and the player regains resting without activating.
        AudioSession.reset()
        AudioSession.configuration = .init("ambient")
        let listenerCenter = NotificationCenter()
        AudioSession.notifications = listenerCenter
        let endedSpeech = AudioSession.claimSpeech(type: "playback") { _ in }
        XCTAssertNotEqual(endedSpeech, 0)
        AudioSession.playerCame(ObjectIdentifier(player))
        AudioSession.listen(ObjectIdentifier(sound)) { event in
            if case .reset = event { AudioSession.release(ObjectIdentifier(sound)) }
        }
        try AudioSession.hold(ObjectIdentifier(sound))
        AudioSession.releaseSpeech(endedSpeech)
        fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
        fake.calls = []
        listenerCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        XCTAssertNil(AudioSession.spoken)
        XCTAssertEqual(fake.storedCategory, .ambient)
        XCTAssertEqual(fake.storedMode, .default)
        XCTAssertEqual(fake.storedOptions, [])
        XCTAssertFalse(fake.calls.contains("activate"))
        AudioSession.playerWent(ObjectIdentifier(player))

        // If speech was replayed before releasing during reset while a holder stayed held,
        // `spoken` stays set until that holder releases so an ambient app still restores ambient.
        AudioSession.reset()
        AudioSession.configuration = .init("ambient")
        let holderCenter = NotificationCenter()
        AudioSession.notifications = holderCenter
        var heldSpeech: UInt64 = 0
        heldSpeech = AudioSession.claimSpeech(type: "playback") { event in
            if event == 3 { AudioSession.releaseSpeech(heldSpeech) }
        }
        XCTAssertNotEqual(heldSpeech, 0)
        try AudioSession.hold(ObjectIdentifier(holder))
        fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
        fake.calls = []
        holderCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        XCTAssertEqual(AudioSession.spoken, "playback")
        XCTAssertEqual(fake.storedCategory, .playback)
        XCTAssertEqual(fake.storedMode, .spokenAudio)
        AudioSession.release(ObjectIdentifier(holder))
        XCTAssertNil(AudioSession.spoken)
        XCTAssertEqual(fake.storedCategory, .ambient)
    }

    func testResetPreservesEndedSpeechConfigurationForSurvivingHolder() throws {
        let video = NSObject(), holder = NSObject()
        let cases: [(String, AVAudioSession.Category, AVAudioSession.CategoryOptions)] = [
            ("ambient", .ambient, []), ("playback", .ambient, []), ("playback-mix", .playback, [.mixWithOthers]),
        ]
        for (value, restingCategory, restingOptions) in cases {
            // Transient prompt + unmuted video -> prompt ends (video retains speech config) -> reset:
            // surviving holder keeps `.playback` / `.voicePrompt`, so a second prompt does not activate `.soloAmbient`.
            AudioSession.reset()
            AudioSession.configuration = .init(value)
            let notifications = NotificationCenter()
            AudioSession.notifications = notifications
            let first = AudioSession.claimSpeech(type: "transient") { _ in }
            XCTAssertNotEqual(first, 0, value)
            AudioSession.playerCame(ObjectIdentifier(video))
            try AudioSession.hold(ObjectIdentifier(video))
            AudioSession.releaseSpeech(first)
            XCTAssertEqual(AudioSession.spoken, "transient", value)

            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            fake.calls = []
            notifications.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
            XCTAssertEqual(AudioSession.spoken, "transient", value)
            XCTAssertEqual(fake.storedCategory, .playback, value)
            XCTAssertEqual(fake.storedMode, .voicePrompt, value)
            XCTAssertEqual(fake.storedOptions, [.duckOthers, .interruptSpokenAudioAndMixWithOthers], value)
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"], value)

            fake.calls = []
            let second = AudioSession.claimSpeech(type: "transient") { _ in }
            XCTAssertNotEqual(second, 0, value)
            XCTAssertEqual(fake.storedCategory, .playback, value)
            XCTAssertEqual(fake.storedMode, .voicePrompt, value)
            XCTAssertEqual(fake.storedOptions, [.duckOthers, .interruptSpokenAudioAndMixWithOthers], value)
            XCTAssertEqual(fake.calls, ["activate"], "\(value): second prompt activates restored speech config")

            AudioSession.releaseSpeech(second)
            AudioSession.release(ObjectIdentifier(video))
            AudioSession.playerWent(ObjectIdentifier(video))
            XCTAssertNil(AudioSession.spoken, value)
            XCTAssertEqual(fake.storedCategory, restingCategory, value)
            XCTAssertEqual(fake.storedMode, .default, value)
            XCTAssertEqual(fake.storedOptions, restingOptions, value)
        }

        // Same when a non-player holder retains ended speech across reset.
        AudioSession.reset()
        AudioSession.configuration = .init("ambient")
        let holderCenter = NotificationCenter()
        AudioSession.notifications = holderCenter
        let first = AudioSession.claimSpeech(type: "transient") { _ in }
        try AudioSession.hold(ObjectIdentifier(holder))
        AudioSession.releaseSpeech(first)
        fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
        fake.calls = []
        holderCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        XCTAssertEqual(AudioSession.spoken, "transient")
        XCTAssertEqual(fake.storedCategory, .playback)
        XCTAssertEqual(fake.storedMode, .voicePrompt)
        XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"])
        fake.calls = []
        let second = AudioSession.claimSpeech(type: "transient") { _ in }
        XCTAssertNotEqual(second, 0)
        XCTAssertEqual(fake.storedCategory, .playback)
        XCTAssertEqual(fake.storedMode, .voicePrompt)
        XCTAssertEqual(fake.calls, ["activate"])
        AudioSession.releaseSpeech(second)
        AudioSession.release(ObjectIdentifier(holder))
        XCTAssertNil(AudioSession.spoken)
        XCTAssertEqual(fake.storedCategory, .ambient)
    }

    func testCallDeactivationObservesResetsBeforeCachingResting() throws {
        let player = NSObject(), holder = NSObject()
        let cases: [(String, AVAudioSession.Category, AVAudioSession.CategoryOptions)] = [
            ("ambient", .ambient, []), ("playback", .ambient, []), ("playback-mix", .playback, [.mixWithOthers]),
        ]
        for (value, restingCategory, restingOptions) in cases {
            // Two CallKit provider resets with a media-services reset between them:
            // the first installs the reset observer before caching resting (whether setCategory
            // ran or readback matched), so the reset clears the cache and the second restores
            // resting before any subsequent hold() runs.
            for preconfigured in [false, true] {
                AudioSession.reset()
                AudioSession.configuration = .init(value)
                let notifications = NotificationCenter()
                AudioSession.notifications = notifications
                fake.storedCategory = preconfigured ? restingCategory : .soloAmbient
                fake.storedMode = .default
                fake.storedOptions = preconfigured ? restingOptions : []
                fake.calls = []
                AudioSession.callActivated(false)
                XCTAssertEqual(fake.storedCategory, restingCategory, "\(value) preconfigured=\(preconfigured)")
                XCTAssertEqual(fake.storedOptions, restingOptions, "\(value) preconfigured=\(preconfigured)")
                XCTAssertFalse(fake.calls.contains("activate"), "\(value) preconfigured=\(preconfigured)")

                // Without an intervening reset, the cached resting configuration skips setCategory.
                fake.calls = []
                AudioSession.callActivated(false)
                XCTAssertEqual(fake.calls, [], "\(value) preconfigured=\(preconfigured): cached resting skips reads and writes")

                // After a media-services reset, the observer clears the cache so the next provider
                // reset restores resting without waiting for hold().
                fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
                fake.calls = []
                notifications.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
                XCTAssertEqual(fake.calls, [], "\(value) preconfigured=\(preconfigured): no live player on reset")
                AudioSession.callActivated(false)
                XCTAssertEqual(fake.storedCategory, restingCategory, "\(value) preconfigured=\(preconfigured)")
                XCTAssertEqual(fake.storedMode, .default, "\(value) preconfigured=\(preconfigured)")
                XCTAssertEqual(fake.storedOptions, restingOptions, "\(value) preconfigured=\(preconfigured)")
                XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"],
                               "\(value) preconfigured=\(preconfigured): second callActivated(false) restores resting after reset")
            }

            // Same after a reset before the first player or hold arrives.
            AudioSession.reset()
            AudioSession.configuration = .init(value)
            let playerCenter = NotificationCenter()
            AudioSession.notifications = playerCenter
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            AudioSession.callActivated(false)
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            fake.calls = []
            playerCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
            AudioSession.playerCame(ObjectIdentifier(player))
            XCTAssertEqual(fake.storedCategory, restingCategory, value)
            XCTAssertEqual(fake.storedMode, .default, value)
            XCTAssertEqual(fake.storedOptions, restingOptions, value)
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"],
                           "\(value): reset cleared cache before playerCame")
            AudioSession.playerWent(ObjectIdentifier(player))

            // Without an intervening reset, playerCame reuses the cached resting configuration.
            AudioSession.reset()
            AudioSession.configuration = .init(value)
            let unchangedCenter = NotificationCenter()
            AudioSession.notifications = unchangedCenter
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            AudioSession.callActivated(false)
            fake.calls = []
            AudioSession.playerCame(ObjectIdentifier(player))
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, [],
                           "\(value): unchanged session needs no redundant setCategory")
            AudioSession.playerWent(ObjectIdentifier(player))

            // Same before a direct hold: hold configures before activating.
            AudioSession.reset()
            AudioSession.configuration = .init(value)
            let holdCenter = NotificationCenter()
            AudioSession.notifications = holdCenter
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            AudioSession.callActivated(false)
            fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
            fake.calls = []
            holdCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
            try AudioSession.hold(ObjectIdentifier(holder))
            XCTAssertEqual(fake.storedCategory, AudioSession.configuration.category, value)
            XCTAssertEqual(fake.storedOptions, AudioSession.configuration.options, value)
            XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure", "activate"],
                           "\(value): hold after callActivated(false) + reset sets category first")
            AudioSession.release(ObjectIdentifier(holder))
        }
    }

    func testPlayerArrivingDuringClaimlessCallActivationRegainsRestingAfterReset() throws {
        let player = NSObject()
        let cases: [(String, AVAudioSession.Category, AVAudioSession.CategoryOptions)] = [
            ("ambient", .ambient, []), ("playback", .ambient, []), ("playback-mix", .playback, [.mixWithOthers]),
        ]
        for (value, restingCategory, restingOptions) in cases {
            for deactivationFails in [false, true] {
                AudioSession.reset()
                AudioSession.configuration = .init(value)
                let notifications = NotificationCenter()
                AudioSession.notifications = notifications
                fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
                fake.calls = []

                // A muted player arrives during a claimless callActivated(true): preparation
                // leaves the session untouched while the call is active, then call deactivation
                // and a subsequent media-services reset must still restore resting without hold().
                AudioSession.callActivated(true)
                AudioSession.playerCame(ObjectIdentifier(player))
                XCTAssertEqual(fake.calls, [], "\(value) fail=\(deactivationFails): call keeps the session untouched")
                XCTAssertEqual(fake.storedCategory, .soloAmbient, "\(value) fail=\(deactivationFails)")

                if deactivationFails { fake.failure = "configure" }
                AudioSession.callActivated(false)
                XCTAssertEqual(fake.storedCategory, deactivationFails ? .soloAmbient : restingCategory,
                               "\(value) fail=\(deactivationFails)")
                XCTAssertFalse(fake.calls.contains("activate"), "\(value) fail=\(deactivationFails)")

                fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
                fake.calls = []
                notifications.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
                XCTAssertEqual(fake.storedCategory, restingCategory,
                               "\(value) fail=\(deactivationFails): reset restores resting for the live player without hold()")
                XCTAssertEqual(fake.storedMode, .default, "\(value) fail=\(deactivationFails)")
                XCTAssertEqual(fake.storedOptions, restingOptions, "\(value) fail=\(deactivationFails)")
                XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"],
                               "\(value) fail=\(deactivationFails): reset configures resting without activating")
                AudioSession.playerWent(ObjectIdentifier(player))
            }
        }
    }

    func testSwitchingNotificationCentersRemovesPreviousObservers() throws {
        let player = NSObject(), holder = NSObject()
        // Register observers on an initial private center so posting didBecomeActiveNotification
        // below never updates NotificationCenter.default's process-wide AppBackground cache.
        AudioSession.reset()
        AudioSession.configuration = .init("ambient")
        let initialCenter = NotificationCenter()
        AudioSession.notifications = initialCenter
        try AudioSession.hold(ObjectIdentifier(holder))
        AudioSession.release(ObjectIdentifier(holder))

        // Switch to a second private center and prepare a live player.
        AudioSession.reset()
        AudioSession.configuration = .init("playback-mix")
        let privateCenter = NotificationCenter()
        AudioSession.notifications = privateCenter
        fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
        AudioSession.playerCame(ObjectIdentifier(player))
        XCTAssertEqual(fake.storedCategory, .playback)
        XCTAssertEqual(fake.storedOptions, [.mixWithOthers])

        var heard: [String] = []
        AudioSession.listen(ObjectIdentifier(holder)) { event in
            switch event {
            case .reset: heard.append("reset")
            case .appActive: heard.append("active")
            case .background, .interruption: break
            }
        }
        fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
        fake.calls = []
        initialCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        initialCenter.post(name: UIApplication.didBecomeActiveNotification, object: nil)
        XCTAssertEqual(heard, [], "previous center must not deliver to the active session")
        XCTAssertEqual(fake.calls, [], "posting to the previous center must leave the fake untouched")
        XCTAssertEqual(fake.storedCategory, .soloAmbient)
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, ["activate"], "reset on the previous center must not clear the cached configuration")
        AudioSession.release(ObjectIdentifier(holder))

        // The selected private center still delivers resets and activity and restores resting.
        fake.calls = []
        privateCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        privateCenter.post(name: UIApplication.didBecomeActiveNotification, object: nil)
        XCTAssertEqual(heard, ["reset", "active"])
        XCTAssertEqual(fake.storedCategory, .playback)
        XCTAssertEqual(fake.storedOptions, [.mixWithOthers])
        XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"])

        // Switching to a third private center removes the second center's observers immediately.
        let nextCenter = NotificationCenter()
        AudioSession.notifications = nextCenter
        heard = []
        fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
        fake.calls = []
        privateCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        XCTAssertEqual(heard, [], "replaced private center must be unsubscribed before observe()")
        XCTAssertEqual(fake.calls, [], "replaced private center must leave the fake untouched")
        XCTAssertEqual(fake.storedCategory, .soloAmbient)

        AudioSession.prepareForOutput()
        XCTAssertEqual(fake.storedCategory, .playback, "installing observers on the new center checks the actual category")
        XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"])
        fake.storedCategory = .soloAmbient; fake.storedMode = .default; fake.storedOptions = []
        fake.calls = []
        privateCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        XCTAssertEqual(heard, [], "replaced private center stays unsubscribed after observe() on the new center")
        XCTAssertEqual(fake.calls, [])
        nextCenter.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        XCTAssertEqual(heard, ["reset"])
        XCTAssertEqual(fake.storedCategory, .playback)
        XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure"])
        AudioSession.playerWent(ObjectIdentifier(player))
    }

    func testDeferredCapturePublishesStateOnlyAfterBackendSucceedsAndDoesNotSkipConcurrentHoldOnFailure() throws {
        let holder = NSObject()
        let entered = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        fake.onCall = { name in
            if name == "activate" { entered.signal(); _ = release.wait(timeout: .now() + 5) }
        }
        fake.failure = "activate"

        var heard: [UInt32] = []
        var failures = 0
        let settled = expectation(description: "failed deferred capture reports 6")
        let id = AudioSession.claimCapture(mode: .measurement, options: [.defaultToSpeaker], background: true, deferred: true,
                                           failure: { _ in failures += 1 }) { code in
            heard.append(code)
            if code == 6 { settled.fulfill() }
        }
        XCTAssertNotEqual(id, 0)
        XCTAssertEqual(entered.wait(timeout: .now() + 5), .success)
        // Before `setActive(true)` returns, confirmed state must NOT be marked active optimistically.
        XCTAssertFalse(AudioSession.isActive, "deferred capture must not mark session active before backend succeeds")
        XCTAssertNil(AudioSession.lastActivatedConfiguration)

        // Release the blocked failing activation and wait for its completion on main.
        fake.onCall = nil
        release.signal()
        wait(for: [settled], timeout: 5)
        XCTAssertEqual(failures, 1)
        XCTAssertEqual(heard, [6])
        XCTAssertFalse(AudioSession.isActive)
        XCTAssertNil(AudioSession.lastActivatedConfiguration)

        // A second deferred capture joining after failure (while first is still held) must hear 6, not 5.
        let joinedRefused = expectation(description: "joining deferred claim hears 6 while session is inactive")
        var joinedHeard: [UInt32] = []
        let second = AudioSession.claimCapture(mode: .measurement, options: [.defaultToSpeaker], background: false, deferred: true) { code in
            joinedHeard.append(code)
            if code == 6 { joinedRefused.fulfill() }
        }
        wait(for: [joinedRefused], timeout: 5)
        XCTAssertEqual(joinedHeard, [6])

        // Releasing both captures restores resting, and a subsequent hold activates cleanly.
        AudioSession.releaseCapture(id)
        AudioSession.releaseCapture(second)
        AudioSession.configuration = .init("playback")
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertTrue(AudioSession.isActive)
        XCTAssertEqual(AudioSession.appliedConfiguration, .init("playback"))
        XCTAssertEqual(AudioSession.lastActivatedConfiguration, .init("playback"))
        XCTAssertEqual(fake.calls.filter { $0 == "configure" || $0 == "activate" }, ["configure", "activate"])
        AudioSession.release(ObjectIdentifier(holder))
    }

    func testSupersededFailedDeferredActivationDoesNotClobberNewerActiveSession() throws {
        let holder = NSObject()
        AudioSession.configuration = .init("playback-mix")
        let failedOnQueue = DispatchSemaphore(value: 0)
        fake.failure = "activate"
        fake.onCall = { name in
            if name == "activate" {
                // Signal right as the failing activation runs; `releaseCapture` + `hold` below execute on main
                // before the stale `DispatchQueue.main.async` completion block runs on the next run-loop turn.
                failedOnQueue.signal()
            }
        }
        var firstHeard: [UInt32] = []
        var firstFailures = 0
        let first = AudioSession.claimCapture(mode: .measurement, options: [.defaultToSpeaker], background: false, deferred: true,
                                              failure: { _ in firstFailures += 1 }) { firstHeard.append($0) }
        XCTAssertEqual(failedOnQueue.wait(timeout: .now() + 5), .success)
        fake.onCall = nil

        // Supersede the failed deferred capture BEFORE its main-thread completion executes:
        // release the capture and activate a sound hold synchronously on main.
        AudioSession.releaseCapture(first)
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertTrue(AudioSession.isActive)
        XCTAssertEqual(AudioSession.appliedConfiguration, .init("playback-mix"))
        XCTAssertEqual(AudioSession.lastActivatedConfiguration, .init("playback-mix"))

        // Drain the main queue so the stale failed completion block runs.
        let drained = expectation(description: "main queue drained")
        DispatchQueue.main.async { drained.fulfill() }
        wait(for: [drained], timeout: 5)

        XCTAssertEqual(firstFailures, 1)
        XCTAssertEqual(firstHeard, [], "released capture must not receive event 6")
        // The newer active sound session must remain intact (no stale wipe of active/applied/activatedConfiguration).
        XCTAssertTrue(AudioSession.isActive, "stale failed completion must not clear active")
        XCTAssertEqual(AudioSession.appliedConfiguration, .init("playback-mix"), "stale failed completion must not clear applied")
        XCTAssertEqual(AudioSession.lastActivatedConfiguration, .init("playback-mix"), "stale failed completion must not clear activatedConfiguration")

        // A second hold must skip both configure and activate because the confirmed state was preserved.
        fake.calls = []
        try AudioSession.hold(ObjectIdentifier(holder))
        XCTAssertEqual(fake.calls, [])
        AudioSession.release(ObjectIdentifier(holder))
    }

    func testDeferredCaptureCancelledBeforeQueueRunsTouchesNothingAndCallSupersedesActivation() throws {
        // Hold `AudioSession.queue` with a barrier block so `claimCapture(deferred: true)` is queued behind it.
        let holdQueue = DispatchSemaphore(value: 0)
        let queueBlocked = DispatchSemaphore(value: 0)
        AudioSession.queue.async {
            queueBlocked.signal()
            _ = holdQueue.wait(timeout: .now() + 5)
        }
        XCTAssertEqual(queueBlocked.wait(timeout: .now() + 5), .success)

        // Case 1: release before the deferred block starts on `queue` — skips setCategory and setActive completely.
        fake.calls = []
        let cancelled = AudioSession.claimCapture(mode: .measurement, options: [.defaultToSpeaker], background: false, deferred: true) { _ in
            XCTFail("released capture must not receive events")
        }
        AudioSession.queue.async { } // no-op to keep ordering clear
        // Release while `holdQueue` is released right after marking cancelled.
        let releaseDone = expectation(description: "cancelled release settled")
        DispatchQueue.global().asyncAfter(deadline: .now() + 0.02) { holdQueue.signal() }
        AudioSession.releaseCapture(cancelled)
        DispatchQueue.main.async { releaseDone.fulfill() }
        wait(for: [releaseDone], timeout: 5)
        XCTAssertFalse(fake.calls.contains("activate"), "cancelled deferred capture must never activate AVAudioSession")
        XCTAssertEqual(fake.storedCategory, .ambient)

        // Case 2: `claimCall` supersedes a queued deferred capture before it runs — never activates over CallKit.
        let holdQueue2 = DispatchSemaphore(value: 0)
        let queueBlocked2 = DispatchSemaphore(value: 0)
        AudioSession.queue.async {
            queueBlocked2.signal()
            _ = holdQueue2.wait(timeout: .now() + 5)
        }
        XCTAssertEqual(queueBlocked2.wait(timeout: .now() + 5), .success)

        fake.calls = []
        var captureHeard: [UInt32] = []
        let captureWoke = expectation(description: "capture under call hears 5")
        let capture = AudioSession.claimCapture(mode: .measurement, options: [.defaultToSpeaker], background: false, deferred: true) { code in
            captureHeard.append(code)
            if code == 5 { captureWoke.fulfill() }
        }
        DispatchQueue.global().asyncAfter(deadline: .now() + 0.02) { holdQueue2.signal() }
        let call = AudioSession.claimCall(video: false) { _ in }
        wait(for: [captureWoke], timeout: 5)
        XCTAssertFalse(fake.calls.contains("activate"), "call-superseded deferred capture must never call setActive(true)")
        XCTAssertEqual(fake.storedCategory, .playAndRecord)
        XCTAssertEqual(fake.storedMode, .voiceChat)
        XCTAssertEqual(captureHeard, [5])
        AudioSession.releaseCapture(capture)
        AudioSession.releaseCall(call)
    }

    func testFailedSpeechActivationRestoresRestingInsteadOfLeavingPlaybackStranded() {
        AudioSession.configuration = .init("ambient")
        fake.failure = "activate"
        let id = AudioSession.claimSpeech(type: "playback") { _ in }
        XCTAssertEqual(id, 0)
        XCTAssertNil(AudioSession.spoken)
        XCTAssertFalse(AudioSession.isActive)
        XCTAssertEqual(fake.storedCategory, .ambient, "failed speech activation restores resting category")
        XCTAssertEqual(fake.storedMode, .default)
    }
}
#endif
