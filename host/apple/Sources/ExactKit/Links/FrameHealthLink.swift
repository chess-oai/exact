// @ref LLP 1047.001 D10 — frame health (LLP 1079.000; ExactFrameHealth) is a
// family (roster `frame_health`) that an app links unless its app.json says
// `"frame_health": { "mode": "off" }`. The core reaches a session's
// collectors, the card and the agent's `perf frames` only through this slot,
// which `ExactFrameHealth.install()` sets. Without it a session holds
// `NoFrameHealth`: no hook records anything, the developer menu's Frame Health
// is dimmed and says why, and the agent's reads say `collection-disabled`.

import Foundation
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif

/// What the core asks of a session's frame health: the hooks of the frame loop and the apply (LLP 1079.000 §4.6), the
/// scrollers', the card's and the agent's reads.
package protocol FrameHealthHosting: AnyObject {
    /// Whether it collects now
    var enabled: Bool { get }
    /// The bounded capture the runtime tags frame work with, 0 when none runs
    var captureID: UInt64 { get }
    /// Whether an agent's live capture runs, which needs the platform's clock
    var liveCapture: Bool { get }
    var hudVisible: Bool { get }
    /// Why the card cannot read and how to change that, for a person; nil when it can
    var unavailableExplanation: (title: String, message: String)? { get }

    func attach(_ session: ExactSession)
    func clockChanged(virtual: Bool)
    func reset()
    func destroy()

    func expireCapture(at now: Double)
    func frameFlags(_ frames: Frames, session: ExactSession) -> UInt64
    func sending(_ kind: UInt8, start: Double, deadline: Double)
    func waits(on kind: UInt8) -> Bool
    func record(arrival: Double, target: Double, period: Double, finished: Double, held: Bool, ran: Bool, sent: UInt8, flags: UInt64)
    func landed(_ kind: UInt8, at now: Double)
    func abandon(_ kind: UInt8)
    /// After a frame or a landing: the card's charts draw what the hooks stored, and its readers get what changed
    func present()
    func stop()
    func requestedRate(_ hertz: Float)
    /// The outermost apply of `batch`, begun at `began`
    func recordApply(_ batch: Batch, began: Double, session: ExactSession)

    #if canImport(UIKit)
    func trackScrolled(_ scroll: UIScrollView)
    func beginScroll(_ view: UIScrollView, session: ExactSession)
    func endScroll(_ view: UIScrollView)
    #else
    func trackScrolled(_ scroll: ChainingScrollView)
    /// Show the card in `container`, or hide it
    func toggleCard(in container: NSView, session: ExactSession)
    #endif

    /// The native-scroll source, once a native scroll was observed
    var nativeSource: (any FrameHealthHosting)? { get }
    func metrics(cursor: [String: Any]?, extra: [String: Any]) -> [String: Any]
    func agentReport(session: ExactSession?, source: (any FrameHealthHosting)?, now: Double, extra: [String: Any], completion: @escaping (Data) -> Void)
    func trackRequest(_ action: String, node: Int?, scroller: AnyObject?, durationMs: Double?, cursor: String?,
                      maximumFramesPerSecond: Int, now: Double, extra: [String: Any]) -> [String: Any]
    func setAgentCapture(_ action: String, duration: Double) -> [String: Any]
    func reply(virtual: Bool) -> [String: Any]
    func uiReply() -> [String: Any]
}

/// The slots are set before any session is made, and read on the main thread.
package enum FrameHealthLink {
    /// A session's frame health, made with the session
    package static var make: (() -> any FrameHealthHosting)?
    #if os(iOS)
    /// Show or hide the developer menu's card
    package static var showCard: ((Bool) -> Void)?
    #endif

    /// Work a frame started that finishes later (LLP 1079.000 §4.6): owner work, which finishes when it lands, and a
    /// canvas render that drew nothing, which finishes when it draws
    package static let tick: UInt8 = 1, advance: UInt8 = 2, canvas: UInt8 = 4
    /// Posted when the card shows or hides
    package static let visibilityChanged = Notification.Name("ExactFrameHealthVisibilityChanged")
    package static let metricsFormat = "exact.frame-health.metrics/2"
    /// Whether the experimental native-scroll source may observe: in a development build (LLP 1079.000 §6.1)
    #if DEBUG
    package static let observesNativeScrolling = !ExactEnv.releaseBuild
    #else
    package static let observesNativeScrolling = false
    #endif
    /// What the developer menu says where frame health is off
    package static let off = (title: "Frame Health Is Off",
        message: "This app turns frame health off with \"frame_health\": { \"mode\": \"off\" } in app.json. To measure frame timings, remove that setting and build the app again.")
}

/// A session's frame health where the build links none: the app turns it off, or a host that embeds Exact links no
/// `ExactFrameHealth`. Each read answers as a collector that is off does.
package final class NoFrameHealth: FrameHealthHosting {
    private let explanation: (title: String, message: String)

    /// `mode`: the bake's (`ExactFrameHealthMode`), `off` where the app turned frame health off
    package init(mode: String? = ExactEnv.appMetadata["ExactFrameHealthMode"] as? String) {
        explanation = mode == "off" ? FrameHealthLink.off : ("Frame Health Is Unavailable",
            "This build links no frame health. A host that embeds Exact links the ExactFrameHealth product and calls ExactFrameHealth.install(), as the composition that --embed writes does.")
    }

    package var unavailableExplanation: (title: String, message: String)? { explanation }
    package var enabled: Bool { false }
    package var captureID: UInt64 { 0 }
    package var liveCapture: Bool { false }
    package var hudVisible: Bool { false }

    package func attach(_ session: ExactSession) {}
    package func clockChanged(virtual: Bool) {}
    package func reset() {}
    package func destroy() {}
    package func expireCapture(at now: Double) {}
    package func frameFlags(_ frames: Frames, session: ExactSession) -> UInt64 { 0 }
    package func sending(_ kind: UInt8, start: Double, deadline: Double) {}
    package func waits(on kind: UInt8) -> Bool { false }
    package func record(arrival: Double, target: Double, period: Double, finished: Double, held: Bool, ran: Bool, sent: UInt8, flags: UInt64) {}
    package func landed(_ kind: UInt8, at now: Double) {}
    package func abandon(_ kind: UInt8) {}
    package func present() {}
    package func stop() {}
    package func requestedRate(_ hertz: Float) {}
    package func recordApply(_ batch: Batch, began: Double, session: ExactSession) {}
    #if canImport(UIKit)
    package func trackScrolled(_ scroll: UIScrollView) {}
    package func beginScroll(_ view: UIScrollView, session: ExactSession) {}
    package func endScroll(_ view: UIScrollView) {}
    #else
    package func trackScrolled(_ scroll: ChainingScrollView) {}
    package func toggleCard(in container: NSView, session: ExactSession) {}
    #endif

    /// Itself, so a read of the native-scroll source says what any other does
    package var nativeSource: (any FrameHealthHosting)? { self }
    package func metrics(cursor: [String: Any]?, extra: [String: Any]) -> [String: Any] {
        refusal(FrameHealthLink.metricsFormat, extra)
    }
    package func agentReport(session: ExactSession?, source: (any FrameHealthHosting)?, now: Double, extra: [String: Any],
                             completion: @escaping (Data) -> Void) {
        completion((try? JSONSerialization.data(withJSONObject: refusal("exact.frame-health/2", extra), options: [.sortedKeys])) ?? Data())
    }
    package func trackRequest(_ action: String, node: Int?, scroller: AnyObject?, durationMs: Double?, cursor: String?,
                              maximumFramesPerSecond: Int, now: Double, extra: [String: Any]) -> [String: Any] {
        ["format": "exact.frame-health.track/1", "available": false, "track": false, "reason": Self.disabled].merging(extra) { _, new in new }
    }
    package func setAgentCapture(_ action: String, duration: Double) -> [String: Any] {
        ["available": false, "capture": false, "reason": Self.disabled]
    }
    package func reply(virtual: Bool) -> [String: Any] {
        ["schemaVersion": 1, "available": false, "status": "disabled", "unavailableReason": explanation.message, "ui": uiReply()]
    }
    package func uiReply() -> [String: Any] {
        ["hostApparatus": true, "identifier": "exact.host.frame-health-overlay", "visible": false, "effectiveVisible": false,
         "windowLocalBounds": NSNull(), "excludedFromAppFindings": true, "excludedFromAppHitTargets": true]
    }

    private static let disabled = "collection-disabled"
    /// A read in `format` refused, with why for a person and the agent's tags
    private func refusal(_ format: String, _ extra: [String: Any]) -> [String: Any] {
        ["format": format, "available": false, "error": Self.disabled, "reason": explanation.message]
            .merging(extra) { _, new in new }
    }
}
