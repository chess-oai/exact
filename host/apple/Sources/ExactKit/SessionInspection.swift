import CExact
import ExactCore
import Foundation

/// An accessibility object standing for one Exact view it is not itself.
/// The platform projection uses this ownership independent of who inspects it.
package protocol InspectionOwned { var inspectionViewId: UInt32? { get } }

public extension ExactEnv {
    #if os(macOS)
    /// The drive opted in to taking keyboard focus to measure active controls.
    package static let agentActivates = agentCarried && environment["EXACT_AGENT_ACTIVATE"] == "1"
    #endif
    /// `EXACT_AGENT_CHROME=platform` (opt-in; splitter rough 4, 11): under
    /// the agent, the native navigation bar and tab bar show as a person
    /// sees them, their items pressing the authored controls they stand for.
    /// The default paints the authored header and tablist in their place.
    static let agentChrome = environment["EXACT_AGENT_CHROME"] ?? "agent"
    /// Whether a driver can reach this launch. On iOS it is named by
    /// `EXACT_AGENT_SOCKET` or `EXACT_AGENT_CONNECT`; the Mac's driver owns
    /// stdio. An iOS launch with `EXACT_AGENT=1` and neither has no driver to
    /// read painted chrome, so it shows what a person sees.
    #if os(iOS) || os(tvOS)
    static let agentDriven = agentMode && (environment["EXACT_AGENT_SOCKET"] != nil || environment["EXACT_AGENT_CONNECT"] != nil)
    #else
    static let agentDriven = agentMode
    #endif
    /// Whether the authored header and tablist paint instead of UIKit's
    /// bars: the agent's default chrome.
    static let authoredChrome = agentDriven && agentChrome != "platform"
    /// Whether the agent paints the popovers a person sees as UIKit's
    /// menus (LLP 1021 D4). `EXACT_AGENT_PRESENTATION=native`, which
    /// `--touch platform` launches with (LLP 1080.000 D7), shows UIKit's:
    /// a real touch opens one and picks its item.
    nonisolated(unsafe) internal(set) static var agentPaints = agentDriven && environment["EXACT_AGENT_PRESENTATION"] != "native"
}

extension ExactSession {
    #if EXACT_AGENT
    /// The runner's inspection API, in development builds only, as the
    /// dispatcher it reaches is (LLP 1047.001 D11).
    public func agent(_ request: String) -> String {
        guard let data = request.data(using: .utf8),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return "{\"error\":\"malformed agent request\"}"
        }
        let op = obj["op"] as? String
        if op == "pictureHold" {
            return "{\"error\":\"pictureHold is internal to the agent\"}"
        }
        if op == "state" {
            return stateReply(obj, via: exact_agent)
        }
        return runtime.ask(exact_agent, request)
    }
    #endif

    /// The runner's `state` for `request` through `export`, with the text in
    /// each live password field's editor as `passwords`: the runner shows every
    /// string equal to one as the mark (LLP 1156.001 D6). A caller's own
    /// `passwords` is replaced.
    func stateReply(_ request: [String: Any] = [:], via export: (ExactRuntime, Int) -> UInt32 = exact_state) -> String {
        var forward = request
        forward.removeValue(forKey: "mask")
        forward["passwords"] = Owner.shared.callMain { presenter.passwordEditorTexts }
        guard let data = try? JSONSerialization.data(withJSONObject: forward) else {
            return "{\"error\":\"unencodable state request\"}"
        }
        return runtime.ask(export, String(decoding: data, as: UTF8.self))
    }

    /// Mask every JSON string value in `sections` (a JSON object the host
    /// appends to `state`) equal to any live password field's value or editor
    /// text (LLP 1156.001 D6).
    func maskStateSections(_ sections: String) -> String {
        let passwords = Owner.shared.callMain { presenter.passwordEditorTexts }
        guard let data = try? JSONSerialization.data(withJSONObject: passwords) else {
            return "{\"error\":\"unencodable state request\"}"
        }
        let request = "{\"passwords\":" + String(decoding: data, as: UTF8.self) + ",\"mask\":" + sections + "}"
        return runtime.ask(exact_state, request)
    }

    /// A line for the runner's journal (LLP 1012 §3; LLP 1035.001 D6).
    public func log(_ line: String) { runtime.log(line) }
    /// The number of live views the presenter holds.
    public var viewCount: Int { presenter.views.count }
    /// The first root's frame size.
    public var rootSize: CGSize { presenter.rootSize }
    /// The viewport's size in points.
    public var viewportSize: CGSize { presenter.viewportSize }
    /// The text engine's counters since this session started.
    public var measureCount: Int { Owner.shared.sync { text.measuring.measureCount } }
    public var measureHits: Int { Owner.shared.sync { text.measuring.measureHits } }
    public var measureSeconds: Double { Owner.shared.sync { text.measuring.measureSeconds } }
    /// The GPU module's and the web arm's status lines.
    public var gpuStatus: String { canvases.status }
    public var webStatus: String { webviews.status }
    /// The window's occlusion changed (macOS): the canvases follow.
    public func occlusionChanged() {
        #if os(macOS)
        canvases.occlusionChanged()
        #endif
        frames.run(frames.hasWork)
    }
    #if os(iOS) || os(tvOS)
    /// A hardware keyboard's Tab when no node of this session holds focus.
    public func moveFocus(backward: Bool) { presenter.moveFocus(backward: backward) }
    #endif
}
