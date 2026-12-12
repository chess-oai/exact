import Foundation
import QuartzCore
import CExact
import ExactCore

#if os(iOS) || os(tvOS)
/// Speculative baked boot started on `exact.owner` as a scene with no launch
/// input of its own connects, so plan decoding, preload collection and initial
/// layout overlap UIKit's construction of its window.
final class LaunchPreboot: @unchecked Sendable {
    let size: CGSize
    let insets: (top: CGFloat, right: CGFloat, bottom: CGFloat, left: CGFloat)
    let started: Double
    let checkpoint: TextEngine.Checkpoint
    /// Written once on `exact.owner` before main synchronizes via `Owner.shared.sync`.
    var result: (batch: Batch, svg: UInt8, early: Bool)?
    init(size: CGSize, insets: (top: CGFloat, right: CGFloat, bottom: CGFloat, left: CGFloat), started: Double, checkpoint: TextEngine.Checkpoint) {
        self.size = size
        self.insets = insets
        self.started = started
        self.checkpoint = checkpoint
    }
}

extension ExactSession {
    private func launchViewportFlags() -> UInt32 {
        let plan = launchPlan ?? app.lastPlan
        if let v = launchViewport, v.plan == plan, let w = launchWholeView, w.plan == plan {
            return (v.cover ? 1 : 0) | (w.whole ? 2 : 0)
        }
        let flags = runtime.on(busy: UInt32(0)) {
            let length = plan.map { runtime.write($0) } ?? 0
            return exact_plan_covers_viewport(runtime.rt, length)
        }
        launchViewport = (plan, (flags & 1) != 0)
        launchWholeView = (plan, (flags & 2) != 0)
        return flags
    }

    /// The initial view needs its layout policy before resources settle.
    package var launchCoversViewport: Bool { (launchViewportFlags() & 1) != 0 }

    /// Whether the first unconditional root is a navigation root whose native
    /// container takes the whole view (`wantsWholeView`).
    package var launchWantsWholeView: Bool { (launchViewportFlags() & 2) != 0 }

    /// Begin booting the embedded baked plan on `exact.owner` while UIKit
    /// builds the scene's window. Only for a scene whose launch carries no
    /// link, activity, notification, shortcut, restoration state or external
    /// plan: the boot commits (its host, persistence and requests), so it
    /// cannot be undone for one that arrives later.
    package func startPreboot(size: CGSize, insets: (top: CGFloat, right: CGFloat, bottom: CGFloat, left: CGFloat) = (0, 0, 0, 0),
                              displayScale: Double, systemDark: Bool? = nil, marksInputs: Bool) {
        guard !booted, state != .destroyed, app.lastPlan == nil, launchPlan == nil, launchPreboot == nil,
              size.width > 0, size.height > 0 else { return }
        let started = CACurrentMediaTime()
        ApplyProfile.begin(); ExactLaunch.shared.bootEntered(self)
        openStartLocation()
        if let systemDark { self.systemDark = systemDark }
        primePreferences()
        primeTime(); shareHost.claimCold(self)
        let geometry = Runtime.ViewChange(screen: .some(size), insets: insets, regions: .some(nil))
        _ = primeView(geometry, fold: .flat, displayScale: displayScale)
        runtime.setMarksInputs(marksInputs)
        let cp = text.checkpoint()
        runtime.setProfileResolver(app.resolver)
        let box = LaunchPreboot(size: size, insets: insets, started: started, checkpoint: cp)
        launchPreboot = box
        bootInFlight = true
        runtime.startBoot(width: size.width, height: size.height) { batch, svg, early in
            box.result = (batch, svg, early)
        }
    }

    /// Serve any pending `callMain` measurement callbacks while a speculative
    /// preboot runs on `exact.owner`.
    package func drainPreboot() {
        if launchPreboot != nil { Owner.shared.drainMainCalls() }
    }

    /// Complete the speculative preboot on the main thread, servicing any
    /// `callMain` measurement requests from `exact.owner` while awaiting it.
    @discardableResult
    func finishPreboot() -> Batch? {
        guard let box = launchPreboot else { return nil }
        launchPreboot = nil
        Owner.shared.sync {}
        guard let (batch, svg, early) = box.result else {
            _ = ApplyProfile.end()
            if bootInFlight { bootInFlight = false; app.sessionBootSettled() }
            return nil
        }
        runtime.finishIslands(svg: svg, evaluatesFromDraw: early)
        if batch.error != nil { text.restore(box.checkpoint) }
        return finishBoot(batch, started: box.started)
    }
}
#endif

extension ExactSession {
    /// Boot under a viewport: a plan file the adapter gave the session, else the
    /// selected generation's plan, else the one baked into the library.
    @discardableResult
    public func boot(size: CGSize) -> Batch { boot(size: size, fallbackSize: nil) }

    /// The location of the visit beneath the route keyed `key` on its stack,
    /// nil for a stack's root (`Runtime.locationBeneath`). For the router's
    /// top it is what the batch that made it the top carried
    /// (`Batch.beneath`), so main does not wait on the owner to learn
    /// whether Back goes (LLP 1072 T2).
    package func locationBeneath(_ key: String) -> String? {
        if let heard = routerBeneath, UInt64(key) == heard.visit { return heard.location.isEmpty ? nil : heard.location }
        return runtime.locationBeneath(key)
    }

    #if DEBUG
    nonisolated(unsafe) static var onWorkEndedForTests: ((ExactSession, Bool) -> Void)?
    #endif

    func beginApply() -> (apply: UInt64, saved: UInt64?) {
        let saved = activeApply
        nextApply &+= 1
        activeApply = nextApply
        return (nextApply, saved)
    }

    /// Releases completed background actions and tells launch and navigation TTI to read outstanding work
    /// again. Work that shows nothing new can end the last of it (a skipped
    /// batch, owner work landing, a canvas replay or an SVG picture done), so
    /// this follows every end of work, not only an apply. `changedScreen` is
    /// true when a completion installed pixels without a batch (`SvgFilterLive`,
    /// `Canvas2DHost`), clearing any pending startup candidate vsync.
    func workEnded(changedScreen: Bool = false, apply: UInt64? = nil) {
        workEndedAt = CACurrentMediaTime()
        notificationHost.backgroundActionsApplied(self)
        ExactLaunch.shared.workEnded(self, changedScreen: changedScreen)
        NavigationMarks.shared.workEnded(self, apply: apply)
        #if DEBUG
        Self.onWorkEndedForTests?(self, changedScreen)
        #endif
    }
}

/// Supplied once per session launch and reused by every replacement runner.
struct LaunchPlace: Equatable {
    let locale: String
    let timeZone: String
    let seed: UInt64
    /// The Region's format with a forced hour cycle (`SessionFacts.currentFormatLocale`), else
    /// empty (the locale); read again when either changes (`formatLocaleChanged`).
    var formatLocale: String
    /// Under the agent, the Unix milliseconds at the clock's zero (LLP
    /// 1027.000.000 D3; default 2026-01-01T00:00:00Z); nil reads the machine.
    let epoch: Double?
    init(environment: [String: String] = ExactEnv.environment) {
        if environment["EXACT_AGENT"] == "1" {
            locale = environment["EXACT_AGENT_LOCALE"] ?? "en-US"
            timeZone = environment["EXACT_AGENT_TIME_ZONE"] ?? "UTC"
            seed = UInt32(environment["EXACT_AGENT_SEED"] ?? "1").map(UInt64.init) ?? 1 // below 2^32 (LLP 1116.005 D5); else 1, as exact_data::crypto takes it
            formatLocale = environment["EXACT_AGENT_FORMAT_LOCALE"] ?? ""
            epoch = environment["EXACT_AGENT_EPOCH"]
                .flatMap(Double.init)
                .flatMap { $0.isFinite && $0 >= 0 && $0.rounded() == $0 ? $0 : nil } ?? 1_767_225_600_000
        } else {
            epoch = nil
            locale = SessionFacts.viewerLocale()
            timeZone = TimeZone.current.identifier
            seed = UInt64(UInt32.random(in: .min ... .max))
            formatLocale = SessionFacts.currentFormatLocale
        }
    }
}
