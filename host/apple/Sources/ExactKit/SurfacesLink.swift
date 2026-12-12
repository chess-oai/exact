// @ref LLP 1047.001 D4 — GPU surfaces and Canvas 2D (the Surfaces
// capability) are a linked capability: their implementation is the
// `ExactSurfaces` module, which an app's composition links only when its
// plan has a surface or a 2D canvas, and installs here. The core names no
// type of theirs: it speaks to them through these protocols, and without the
// module it holds the do-nothing defaults below — a plan that uses Surfaces
// is refused at boot (`Unlinked("surfaces")`), so they are never asked for
// a canvas.
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif
import CExact

/// What the core asks of the capability.
package protocol SurfacesCapability: AnyObject {
    /// A session's GPU surfaces.
    func canvases() -> Canvases
    /// A presenter's 2D canvases.
    func canvas2D() -> Canvas2DCanvases
    /// A `canvas` node's GPU view.
    func makeMetalView() -> MetalView
    /// Canvas 2D for a new session: its text measurer, the image handles it
    /// decodes and lets go, its held replays, and the display scale it backs
    /// at, now and when the window moves (LLP 1056 D4, D5, D8, D9).
    func wire(_ session: ExactSession, scale: CGFloat)
    /// The display's scale changed: the canvases redraw at it (D4).
    func display(_ runtime: Runtime, scale: CGFloat) -> Batch
    /// Canvas draws in a turn of their own (LLP 1072 §8.5).
    func deferDraws(_ runtime: Runtime)
    /// The owed canvas draws on the owner, not waited for (LLP 1072 §8.5).
    func draw(_ runtime: Runtime, done: @escaping (RuntimeCompletion) -> Void)
    /// One canvas capture op (`mode: "canvas"` surface work, LLP 1056 D9).
    func capture(_ session: ExactSession, _ op: [String: Any])
    /// Whether a surface wants the pointer locked.
    var pointerLockPreferred: Bool { get }
    /// Whether a GPU module is loaded, so a new generation's shaders matter.
    var shadersLoaded: Bool { get }
    /// Whether the loaded module accepts a generation's shaders.
    func acceptsShaders(_ sources: [String: Data]) -> Bool
    /// Hand a committed generation's shaders to the loaded module.
    func replaceShaders(_ sources: [String: Data])
}

/// The agent's clock over every world (LLP 1046.001).
package struct WorldClock {
    package var pending = false
    package var settleAt: Double?
    package var nextTickAt: Double?
    package var reply: [String: Any] = [:]
    package init(pending: Bool = false, settleAt: Double? = nil, nextTickAt: Double? = nil, reply: [String: Any] = [:]) {
        self.pending = pending
        self.settleAt = settleAt
        self.nextTickAt = nextTickAt
        self.reply = reply
    }
}

/// A session's GPU surfaces, as the core sees them.
package protocol Canvases: AnyObject {
    var session: ExactSession? { get set }
    var ready: Bool { get }
    var failed: String? { get }
    var isEmpty: Bool { get }
    var status: String { get }
    var wantsFrames: Bool { get }
    /// Renders that drew since launch, so a display-link callback can tell whether it drew one.
    var drawn: Int { get }
    /// Whether a canvas render drew nothing, as without its drawable, and has not drawn since. Each
    /// waiting render draws when a drawable lands; once none waits, `Frames.canvasDrawn` says so,
    /// and a waiting canvas that leaves first calls `Frames.canvasLost`.
    var awaitingDrawable: Bool { get }
    var frameNow: Double? { get set }
    func reset()
    func surface(view: NodeView, name: String, values: Data)
    func destroy(view: UInt32)
    func loadIfNeeded()
    func surfaceWork(_ op: [String: Any], generation: Int)
    @discardableResult func post(_ name: String, _ text: String) -> String?
    func hasSurface(_ name: String) -> Bool
    func surfaceName(_ view: UInt32) -> String?
    func surfaceNames() -> [String]
    func waiting(_ name: String) -> Bool
    /// A sensor input's event for the live canvas of surface `name` (LLP 1133.013 D6); false when none is live.
    @discardableResult func sensor(_ name: String, _ event: [String: Any]) -> Bool
    /// A package's sample for surface `surface`'s canvas input, or its end
    /// (LLP 1133.013 D6): kept until the next display frame delivers it.
    func sensorWrite(_ surface: String, _ sensor: String, _ values: [Double], dropped: Int, at: Double, ended: Bool)
    func period(_ ms: Double)
    /// The display callback this tick runs in, on the frame clock: its own
    /// timestamp, when it began to run, and the display's fastest period.
    func hostFrame(raw: Double, callback: Double, fastest: Double)
    /// The display rate the canvases that want frames are capped at (the
    /// highest of their caps, `Surface::max_fps`); 0 when any is uncapped.
    var frameCap: Int { get }
    func tick(now: Double) -> Bool
    func settle(now: Double)
    func cancelMovedControls()
    func captureIfNeeded()
    func scheduleCapture()
    func wantsInput(_ id: UInt32) -> Bool
    func input(_ view: NodeView, _ event: [String: Any], timestamp: Double?) -> Bool
    func pressedControlKey(_ code: String, down: Bool, canvas: UInt32?, timestamp: Double?) -> Bool
    func ownsControl(_ node: UInt32) -> Bool
    func cancelControls(of node: UInt32)
    func control(_ node: NodeView, _ phase: String, id contact: Int, point: CGPoint, timestamp: Double?) -> Bool
    func reconcileFocus(focused node: NodeView?)
    func refreshLifecycle()
    func lifecycleFrame()
    var lifecycleNeedsRetry: Bool { get }
    // The agent's seams (LLP 1046.001).
    func waitUntilReady() -> Bool
    func sampledFrame(of view: NodeView) -> CGImage?
    func decorate(_ request: [String: Any], _ reply: [String: Any]) -> [String: Any]
    func worlds(_ request: [String: Any]) -> [[String: Any]]
    func restoreReply(_ reply: [String: Any]) -> [String: Any]
    func releaseContact(_ request: [String: Any]) -> [String: Any]?
    func clock(settle: Bool) -> WorldClock
    #if EXACT_AGENT
    func world(_ agent: Agent, _ request: [String: Any]) -> [String: Any]
    func type(_ agent: Agent, _ view: NodeView, _ request: [String: Any]) -> [String: Any]
    #endif
    #if os(macOS)
    func occlusionChanged()
    func readback(view: NodeView) -> NSBitmapImageRep?
    #else
    func readback(view: NodeView) -> UIImage?
    func picture(of view: NodeView) -> CGImage?
    #endif
}

extension Canvases {
    package func input(_ view: NodeView, _ event: [String: Any]) -> Bool { input(view, event, timestamp: nil) }
    func pressedControlKey(_ code: String, down: Bool, timestamp: Double?) -> Bool {
        pressedControlKey(code, down: down, canvas: nil, timestamp: timestamp)
    }
    func pressedControlKey(_ code: String, down: Bool) -> Bool {
        pressedControlKey(code, down: down, canvas: nil, timestamp: nil)
    }
}

/// A presenter's 2D canvases, as the core sees them.
package protocol Canvas2DCanvases: AnyObject {
    var textEngine: (() -> TextEngine?)? { get set }
    var assetBytes: ((String) -> Data?)? { get set }
    var onImage: ((String, CGImage?) -> Void)? { get set }
    var onRelease: ((String) -> Void)? { get set }
    var onHeld: ((UInt32, Bool) -> Void)? { get set }
    var onScale: ((CGFloat) -> Void)? { get set }
    var onReplayEnded: ((Bool) -> Void)? { get set }
    var loadingCount: Int { get }
    func apply(_ id: UInt32, _ payload: [String: Any], layer parent: CALayer?)
    /// Places the bitmap of `id` at `box`, its view's content box, clipped
    /// to the content edge's `radii`; every later bitmap shows there too.
    func place(_ id: UInt32, in box: CGRect, radii: [CGSize], placement: @escaping (CGSize) -> CGRect)
    func forget(_ id: UInt32)
    func reset()
    func load(_ srcs: [String])
    /// Lets go handles no mounted canvas asks for any more.
    func drop(_ srcs: [String])
    func pictureChanged(_ src: String)
    /// Lands before the frame commits the first pixels of each canvas that `shows` and has shown none.
    func landFirstPixels(where shows: (UInt32) -> Bool)
    func waitForReplays(timeout: TimeInterval)
    /// The kept bitmap of canvas `id` encoded as `type` at `quality`, or as a
    /// PNG where ImageIO cannot write that type; nil when it cannot be encoded
    /// (LLP 1056 D9, as amended for expo/exact#188 and #504). `snapshot` runs
    /// the copy synchronously and marks it owned before encoding begins.
    func capture(_ id: UInt32, lifetime: UInt64, generation: UInt32, sequence: UInt64, width: Int, height: Int, type: String, quality: Double?, snapshot: @escaping (() -> Bool) -> Bool, done: @escaping (Data?) -> Void)
}

extension Canvas2DCanvases {
    func waitForReplays() { waitForReplays(timeout: 1) }
}

/// A GPU surface's view (a node's `metal`).
#if os(macOS)
package protocol MetalView: NSView {}
#else
package protocol MetalView: UIView {
    var metalLayer: CAMetalLayer { get }
}
#endif

/// A GPU surface's input: the pointer, keys and touches it takes.
package protocol CanvasInput: AnyObject {
    func blur()
    /// The canvas, or a control in it, took the focus.
    func focused()
    /// The canvas, or a control in it, gave the focus up.
    func focusLeft()
    #if os(macOS)
    func pointer(_ event: NSEvent, phase: String) -> Bool
    func key(_ event: NSEvent, down: Bool, source: NodeView) -> Bool
    func flags(_ event: NSEvent, source: NodeView) -> Bool
    func wheel(_ event: NSEvent) -> Bool
    #else
    func touches(_ values: Set<UITouch>, phase: String, source: NodeView, event: UIEvent?) -> Bool
    func presses(_ presses: Set<UIPress>, down: Bool, source: NodeView) -> Bool
    #endif
}
extension CanvasInput {
    package func focused() {}
    package func focusLeft() {}
}

/// The Surfaces module, installed by the composition.
package enum SurfacesLink {
    package static var installed: SurfacesCapability?
}

/// Whether a pointer lock is wanted (`ExactIOS` asks): a GPU surface's.
public enum ExactPointerLock {
    public static var preferred: Bool { SurfacesLink.installed?.pointerLockPreferred ?? false }
}

/// An app without the capability: no GPU surface.
final class NoCanvases: Canvases {
    weak var session: ExactSession?
    var ready: Bool { true }
    var failed: String? { nil }
    var isEmpty: Bool { true }
    var status: String { "not linked" }
    var wantsFrames: Bool { false }
    var frameCap: Int { 0 }
    func hostFrame(raw: Double, callback: Double, fastest: Double) {}
    var drawn: Int { 0 }
    var awaitingDrawable: Bool { false }
    var frameNow: Double?
    func reset() {}
    func surface(view: NodeView, name: String, values: Data) {}
    func destroy(view: UInt32) {}
    func loadIfNeeded() {}
    func surfaceWork(_ op: [String: Any], generation: Int) {}
    func post(_ name: String, _ text: String) -> String? { nil }
    func hasSurface(_ name: String) -> Bool { false }
    func surfaceName(_ view: UInt32) -> String? { nil }
    func surfaceNames() -> [String] { [] }
    func waiting(_ name: String) -> Bool { false }
    func sensor(_ name: String, _ event: [String: Any]) -> Bool { false }
    func sensorWrite(_ surface: String, _ sensor: String, _ values: [Double], dropped: Int, at: Double, ended: Bool) {}
    func period(_ ms: Double) {}
    func tick(now: Double) -> Bool { false }
    func settle(now: Double) {}
    func cancelMovedControls() {}
    func captureIfNeeded() {}
    func scheduleCapture() {}
    func wantsInput(_ id: UInt32) -> Bool { false }
    func input(_ view: NodeView, _ event: [String: Any], timestamp: Double?) -> Bool { false }
    func pressedControlKey(_ code: String, down: Bool, canvas: UInt32?, timestamp: Double?) -> Bool { false }
    func ownsControl(_ node: UInt32) -> Bool { false }
    func cancelControls(of node: UInt32) {}
    func control(_ node: NodeView, _ phase: String, id contact: Int, point: CGPoint, timestamp: Double?) -> Bool { false }
    func reconcileFocus(focused node: NodeView?) {}
    func refreshLifecycle() {}
    func lifecycleFrame() {}
    var lifecycleNeedsRetry: Bool { false }
    func waitUntilReady() -> Bool { true }
    func sampledFrame(of view: NodeView) -> CGImage? { nil }
    func decorate(_ request: [String: Any], _ reply: [String: Any]) -> [String: Any] { reply }
    func worlds(_ request: [String: Any]) -> [[String: Any]] { [] }
    func restoreReply(_ reply: [String: Any]) -> [String: Any] { reply }
    func releaseContact(_ request: [String: Any]) -> [String: Any]? { nil }
    func clock(settle: Bool) -> WorldClock { WorldClock() }
    #if EXACT_AGENT
    func world(_ agent: Agent, _ request: [String: Any]) -> [String: Any] { ["error": "view \(request["id"] ?? "undefined") has no world"] }
    func type(_ agent: Agent, _ view: NodeView, _ request: [String: Any]) -> [String: Any] { ["error": "view \(view.id) has no world"] }
    #endif
    #if os(macOS)
    func occlusionChanged() {}
    func readback(view: NodeView) -> NSBitmapImageRep? { nil }
    #else
    func readback(view: NodeView) -> UIImage? { nil }
    func picture(of view: NodeView) -> CGImage? { nil }
    #endif
}

/// An app without the capability: no 2D canvas.
final class NoCanvas2D: Canvas2DCanvases {
    var textEngine: (() -> TextEngine?)?
    var assetBytes: ((String) -> Data?)?
    var onImage: ((String, CGImage?) -> Void)?
    var onRelease: ((String) -> Void)?
    var onHeld: ((UInt32, Bool) -> Void)?
    var onScale: ((CGFloat) -> Void)?
    var onReplayEnded: ((Bool) -> Void)?
    var loadingCount: Int { 0 }
    func apply(_ id: UInt32, _ payload: [String: Any], layer parent: CALayer?) {}
    func place(_ id: UInt32, in box: CGRect, radii: [CGSize], placement: @escaping (CGSize) -> CGRect) {}
    func forget(_ id: UInt32) {}
    func reset() {}
    func load(_ srcs: [String]) {}
    func drop(_ srcs: [String]) {}
    func pictureChanged(_ src: String) {}
    func landFirstPixels(where shows: (UInt32) -> Bool) {}
    func waitForReplays(timeout: TimeInterval) {}
    func capture(_ id: UInt32, lifetime: UInt64, generation: UInt32, sequence: UInt64, width: Int, height: Int, type: String, quality: Double?, snapshot: @escaping (() -> Bool) -> Bool, done: @escaping (Data?) -> Void) { done(nil) }
}
