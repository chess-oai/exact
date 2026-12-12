// What a package's Swift implementation of a module sees of exact2 (LLP
// 1133.001 D5; LLP 1133.009 D10 items 1-3; LLP 1133.008 D8 item 9): the
// `ExactPackage` module, compiled on its own before the packages, which
// import it. The seam links into the app module; each package's implementation
// links into its own library, loaded at first use (LLP 1067.000.001). Its
// adapter keeps one instance per session. Nothing of ExactKit or of the
// app's own module is reachable from here.
//
// Every entry is on the main thread (LLP 1067.000 D4).
import AVFoundation
import Darwin
import Foundation
import Security
#if os(macOS)
import AppKit
/// The platform's view a package's view puts in its node's box.
public typealias ExactPackagePlatformView = NSView
#else
import UIKit
/// The platform's view a package's view puts in its node's box.
public typealias ExactPackagePlatformView = UIView
#endif

/// What a package refuses, said by name (a view it does not serve, props it cannot take).
public struct ExactPackageRefusal: Error, CustomStringConvertible {
    public let description: String
    public init(_ description: String) { self.description = description }
}

public struct ExactViewBinding: Equatable, Codable {
    public let value: String, origin: String
    public init(value: String, origin: String) { self.value = value; self.origin = origin }
}

/// The events a package's view sends its element, which Contract's handlers
/// take (`message=`, `load=`, …), and its natural size. Any thread.
public final class ExactPackageEvents {
    private let send: (UInt32, String) -> Void
    private let size: (CGSize?) -> Void
    public init(send: @escaping (UInt32, String) -> Void, size: @escaping (CGSize?) -> Void) { self.send = send; self.size = size }
    public func press() { send(0, "") }
    public func change(_ value: String) { send(1, value) }
    public func hover(_ over: Bool) { send(2, over ? "true" : "false") }
    public func focus() { send(3, "") }
    public func blur() { send(4, "") }
    public func key(_ name: String) { send(5, name) }
    public func submit() { send(6, "") }
    public func load() { send(7, "") }
    public func message(_ text: String) { send(8, text) }
    /// An event the view declares beyond the nine (LLP 1133.021 §9 item 2),
    /// `args` in the declared types' JSON: the handler named for it runs
    /// with them decoded. Sent as a message the runner recognises; not sent
    /// when `args` are not JSON (a NaN, an infinity).
    public func emit(_ name: String, _ args: [Any]) {
        let body: [String: Any] = ["exact:event": name, "args": args]
        // `data(withJSONObject:)` raises, uncaught by `try?`, for what this refuses.
        guard JSONSerialization.isValidJSONObject(body), let data = try? JSONSerialization.data(withJSONObject: body),
              let text = String(data: data, encoding: .utf8) else { return }
        send(8, text)
    }
    /// Preferred content size in points; an authored size wins; nil forgets it.
    public func intrinsicSize(_ s: CGSize?) { size(s) }
}

/// One instance of a view a package serves (LLP 1133.001 D1), made by the
/// session's implementation (`ExactPackage.view`).
public protocol ExactPackageView: AnyObject {
    /// The view the host puts in the node's box; it fills the box.
    var view: ExactPackagePlatformView { get }
    #if os(iOS) || os(tvOS)
    /// The controller whose view is `view`, or nil for a plain view. The
    /// host makes it a child of the controller its node shows in (a
    /// route's) once that controller exists, and moves it when the node
    /// shows in another (a dialog's sheet), as for an app's
    /// `ExactNativeScreen`. The package never adds it to a parent itself.
    var controller: UIViewController? { get }
    /// How the view takes part in its owner's safe area (LLP 1123 D15), or nil to keep to itself.
    var safeArea: ExactPackageSafeArea? { get }
    #endif
    /// Every prop, as strings, replaced on each change; throw to refuse them.
    func setProps(_ props: [String: String]) throws
    /// Last call: the node is gone.
    func destroy()
}

public extension ExactPackageView {
    #if os(iOS) || os(tvOS)
    var controller: UIViewController? { nil }
    var safeArea: ExactPackageSafeArea? { nil }
    #endif
    func destroy() {}
}

#if os(iOS) || os(tvOS)
/// How a package's view takes part in its owner's safe area (LLP 1123 D15): what the host may write
/// and what the view lends it, fixed while the view is attached.
public final class ExactPackageSafeArea {
    /// Whether the host clears the unsafe area still owed in the view through `controller`'s
    /// `additionalSafeAreaInsets`, as its own tagged contribution beside the package's; a view with no
    /// controller is the view of one the host makes and contains, kept with the view while it lives.
    public let adjustsAdditionalSafeAreaInsets: Bool
    /// The scroll views whose content inset, indicator insets and adjustment the view lends the host.
    public let scrollViews: [ScrollView]
    /// A SwiftUI host's `safeAreaRegions.rawValue` as its controller has them, nil where no SwiftUI
    /// view is hosted.
    public let safeAreaRegions: UInt?
    /// Undoes the view's own changes after the host has given back what it wrote and borrowed.
    public let release: () -> Void

    public init(adjustsAdditionalSafeAreaInsets: Bool = false, scrollViews: [ScrollView] = [],
                safeAreaRegions: UInt? = nil, release: @escaping () -> Void = {}) {
        self.adjustsAdditionalSafeAreaInsets = adjustsAdditionalSafeAreaInsets
        self.scrollViews = scrollViews
        self.safeAreaRegions = safeAreaRegions
        self.release = release
    }

    /// A scroll view lent to the host, which keeps its native parent.
    public struct ScrollView {
        public let view: UIScrollView
        /// The `id` of the box whose scroll policy it takes, in the same owner; nil for the view's own box.
        public let anchor: String?
        /// Lays the view out clearing no more than the container clearance given, in its own
        /// coordinates, and returns what it cleared; nil where its layout clears none.
        public let layout: ((UIEdgeInsets) -> UIEdgeInsets)?

        public init(_ view: UIScrollView, anchor: String? = nil, layout: ((UIEdgeInsets) -> UIEdgeInsets)? = nil) {
            self.view = view
            self.anchor = anchor
            self.layout = layout
        }
    }
}
#endif

/// A member's requests and result decoder for one credential ceremony
/// (LLP 1133.014 D10 item 2). Platform objects cross this seam as NSObject.
public struct ExactCredentialRequest {
    public let requests: [NSObject]
    public let answer: (NSObject) -> [String: Any]?
    public init(requests: [NSObject], answer: @escaping (NSObject) -> [String: Any]?) {
        self.requests = requests; self.answer = answer
    }
}

public protocol ExactCredentialMember: AnyObject {
    func credentialRequest(_ args: [String: Any]) throws -> ExactCredentialRequest
}

public struct ExactCredentialFailure: Error {
    public let json: [String: Any]
    public init(_ json: [String: Any]) { self.json = json }
}

/// A package-owned output directory held by descriptor. Every file is opened
/// relative to that descriptor, so replacing its path cannot redirect a
/// later write (LLP 1133.009 D10 item 4).
public final class ExactPackageDirectory: @unchecked Sendable {
    private let handle: FileHandle
    fileprivate init(_ handle: FileHandle) { self.handle = handle }

    /// Append `data` to one regular file in this directory, creating it with
    /// owner-only permissions. A link or a name containing a path separator
    /// is refused.
    public func append(_ data: Data, to name: String) -> Bool {
        guard !name.isEmpty, name != ".", name != "..", !name.contains("/"), !name.contains("\0") else { return false }
        let fd = openat(handle.fileDescriptor, name, O_WRONLY | O_APPEND | O_CREAT | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK, 0o600)
        guard fd >= 0 else { return false }
        let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        var info = stat()
        guard fstat(fd, &info) == 0, info.st_mode & S_IFMT == S_IFREG else { try? file.close(); return false }
        do {
            try file.write(contentsOf: data)
            try file.close()
            return true
        } catch {
            try? file.close()
            return false
        }
    }
}

/// Shared by contexts of the same session. Registrations do not keep a
/// package alive; each returned request keeps its own decoder until completion.
public final class ExactCredentialMembers {
    private final class WeakTable {
        weak var value: ExactCredentialMembers?
        init(_ value: ExactCredentialMembers) { self.value = value }
    }
    private final class WeakMember {
        weak var value: ExactCredentialMember?
        init(_ value: ExactCredentialMember) { self.value = value }
    }
    private static var sessions: [String: WeakTable] = [:]
    private let session: String
    private var members: [String: WeakMember] = [:]
    private struct Ceremony {
        let id: ObjectIdentifier
        let replaceable: Bool, modal: Bool
        let start: () -> Void
        let cancel: ([String: Any]) -> Void
        var started = false
    }
    private var ceremonies: [Ceremony] = []
    private var active: ObjectIdentifier?
    private var changing = 0
    private var advancing = false

    private init(_ session: String) { self.session = session }
    deinit { Self.sessions[session] = nil }

    fileprivate static func table(_ session: String) -> ExactCredentialMembers {
        if let table = sessions[session]?.value { return table }
        let table = ExactCredentialMembers(session)
        sessions[session] = WeakTable(table)
        return table
    }

    public func register(_ name: String, member: ExactCredentialMember) { members[name] = WeakMember(member) }
    public func unregister(_ name: String, member: ExactCredentialMember) {
        if members[name]?.value === member { members[name] = nil }
    }
    public func request(_ name: String, args: [String: Any]) throws -> ExactCredentialRequest {
        guard let member = members[name]?.value else {
            throw ExactCredentialFailure(["error": "NotSupportedError", "message": "no credential member registered for \(name)"])
        }
        return try member.credentialRequest(args)
    }

    /// Native credential sheets wait in session order. A newer ceremony
    /// first ends passive identity and conditional gets (LLP 1133.014 D5).
    /// Call `finish` after replying; closures must not retain the ceremony.
    public func enqueue(_ ceremony: AnyObject, replaceable: Bool, modal: Bool,
                        start: @escaping () -> Void, cancel: @escaping ([String: Any]) -> Void) {
        changing += 1
        let replaced = ceremonies.filter { $0.replaceable }
        ceremonies.append(Ceremony(id: ObjectIdentifier(ceremony), replaceable: replaceable, modal: modal, start: start, cancel: cancel))
        for held in replaced { held.cancel(["error": "AbortError"]) }
        changing -= 1
        advance()
    }

    public func finish(_ ceremony: AnyObject) {
        let id = ObjectIdentifier(ceremony)
        ceremonies.removeAll { $0.id == id }
        if active == id { active = nil }
        advance()
    }

    public func cancel(_ pending: [AnyObject]) {
        let ids = Set(pending.map(ObjectIdentifier.init))
        cancel(ceremonies.filter { ids.contains($0.id) }, answer: ["error": "AbortError"])
    }

    /// The host ends all credential calls before destroying the session's packages.
    public static func cancelSession(_ session: String) {
        guard let table = sessions[session]?.value else { return }
        table.cancel(table.ceremonies, answer: ["error": "AbortError"])
    }

    /// Backgrounding ends sheets and their waiting calls, preserving AutoFill.
    public func cancelSheets() {
        cancel(ceremonies.filter { $0.modal }, answer: ["error": "NotAllowedError"])
    }

    private func cancel(_ pending: [Ceremony], answer: [String: Any]) {
        changing += 1
        for held in pending { held.cancel(answer) }
        changing -= 1
        advance()
    }

    private func advance() {
        guard changing == 0, !advancing else { return }
        advancing = true
        defer { advancing = false }
        while let index = ceremonies.firstIndex(where: { !$0.started && (!$0.modal || active == nil) }) {
            ceremonies[index].started = true
            let next = ceremonies[index]
            if next.modal { active = next.id }
            next.start()
        }
    }
}

/// The session an implementation instance belongs to.
public final class ExactPackageContext {
    public let credentials: ExactCredentialMembers
    /// The session's track table, shared by its implementations (LLP
    /// 1133.009 D10 item 6).
    public let tracks: ExactTracks
    /// The process's audio session, which the host owns (D7, D10 item 5).
    public let audioSession: ExactAudioSession
    private let fileFn: (String) -> URL?, directoryFn: (String) -> URL?, assetFn: (String) -> URL?
    private let replaceDirectoryFn: (String) -> FileHandle?
    /// Under the agent, unless the drive bound the implementation as in
    /// production (`--bind`): an implementation that is its own substitute
    /// then opens no device and asks the OS for nothing (LLP 1133.006 D8).
    public let agent: Bool
    /// The trust with which the host was built.
    #if EXACT_DEVELOPMENT
    public let development = true
    #else
    public let development = false
    #endif
    /// The session's id, unique in the process: what a process object
    /// shared by sessions (a capture, a photo output) keys its consumers by.
    public let session: String
    /// The host's own id for the session, which what the host keeps for it
    /// is named by: under the agent, the private pasteboard its `copyText`
    /// and @exact/clipboard write (LLP 1133.006 §7). New at each launch.
    public let hostSession: String
    /// The session's label, the same at every launch: what the embedder
    /// named it (`makeSession(label:)`; the sample host's `a` and `b`); in
    /// an app, `main`, and on the Mac a later window `window-2`, `window-3`
    /// in the order they open. What a package keeps for one session across
    /// launches is keyed by it: the sessions of one app share `data`.
    public let label: String
    /// The session's directories behind `app:/data`, `app:/cache` and
    /// `app:/tmp`: the app's own, or under the agent its drive's store (a
    /// named one, `EXACT_AGENT_STORAGE`, kept across the drive's launches).
    public let data: URL, cache: URL, temporary: URL
    /// Who made the call being answered now (`app`, `tool`, `wake`,
    /// `action`, `device`, or `press`: a live press of a recording control,
    /// which may start the microphone, LLP 1126.004 D4): set by the host before each `later`,
    /// read by an implementation at its entry, as a capture's first lease is
    /// refused to a tool's read (LLP 1133.009 D6).
    public var origin = "app"
    /// The runner's number for the send being answered now, set beside
    /// `origin`: the one `cancel(_:)` names when the call is let go (LLP
    /// 1133.016 D15 item 2). Nil for a read.
    public var request: Int?
    /// The current read or release's number. Event producers capture it at installation.
    public var registration: UInt64?
    /// Whether the app is in the foreground, as the runner's admission reads
    /// it; the host sets it before `foreground(_:)` is told each change.
    public var foreground = true
    /// The session's canvases, whose input an implementation may feed (LLP
    /// 1133.013 D6).
    public let surfaces: ExactSurfaces
    private let changedFn: (String) -> Void
    private let logFn: (String) -> Void
    private let nowFn: () -> Double
    private let pictureFn: (UInt32, String) -> Void
    private let orientationFn: () -> Double
    private let viewFn: () -> ExactPackagePlatformView?
    private let invokeFn: (String, String, [String: Any], @escaping ([String: Any]) -> Void) -> Void
    private let emitFn: (String, [Any], UInt64?) -> Void
    private let stateFn: ([String: Any]) -> Void
    private let activationFn: (String, [Any], String?) -> [AnyHashable: Any]
    private let wakeFn: (String, [Any], String, @escaping (String) -> Void) -> Void
    private let expireWakeFn: (String) -> Void
    /// The host's wake requests (LLP 1133.017 D8).
    public let wakes: ExactWakes
    /// The host's transfer carrier (LLP 1133.017 D8, D10).
    public let transfers: ExactTransfers
    /// The host's list of the app icon's shortcuts (LLP 1133.023 D15 item 2).
    public let shortcuts = ExactShortcutStore()
    /// The host's content index mirror (LLP 1133.023 D4, D15 item 2).
    public let contentIndex = ExactContentIndexStore()
    public let placedWidgets = ExactWidgetPlacements()
    /// The process's pad slots (LLP 1133.022 D10 item 1); nil on a host
    /// older than them, where a pad module reads no pads (item 4).
    public let pads: ExactPads?
    private let afterFn: (Double, Bool, @escaping () -> Void) -> () -> Void
    /// The host's region carrier (LLP 1133.021 D14).
    public let regions: ExactRegions
    /// The app's remote-notification registration, kept by the host (LLP
    /// 1133.004 §9 P3).
    public let push: ExactPushRegistration
    /// The host-owned CallKit & VoIP PushKit carrier (LLP 1133.033 D9, D12).
    public let calls: ExactCallsCarrier
    /// The host events held for this session (LLP 1133.001.000 D2).
    public let hostEvents: ExactHostEvents
    /// The package's configuration (LLP 1133.021 §9 item 7): each key its
    /// interface's `exact.json` declares under `config.ios`, `config.macos`
    /// or `config.tvos`, for this build's platform, that the app's
    /// `app.json` gives under `packages.<interface>.<platform>`, a key typed
    /// `env` as the variable's value when the app was built: a `String`, a
    /// number or a `Bool` as declared. A key given no value is absent. Read at
    /// build: changing one is a new binary.
    public let config: [String: Any]

    public init(agent: Bool, session: String, hostSession: String = "", label: String? = nil,
                data: URL? = nil, cache: URL? = nil, temporary: URL? = nil, changed: @escaping (String) -> Void,
                log: @escaping (String) -> Void, now: @escaping () -> Double,
                tracks: ExactTracks = ExactTracks(), file: @escaping (String) -> URL? = { _ in nil },
                directory: @escaping (String) -> URL? = { _ in nil },
                replaceDirectory: @escaping (String) -> FileHandle? = { _ in nil },
                asset: @escaping (String) -> URL? = { _ in nil },
                audioSession: ExactAudioSession = ExactAudioSession { _, _, _, _ in nil },
                picture: @escaping (UInt32, String) -> Void = { _, _ in },
                surfaces: ExactSurfaces = ExactSurfaces { _ in nil }, orientation: @escaping () -> Double = { 0 },
                view: @escaping () -> ExactPackagePlatformView? = { nil },
                invoke: @escaping (String, String, [String: Any], @escaping ([String: Any]) -> Void) -> Void = { _, _, _, reply in reply(["error": "NotSupportedError"]) },
                emit: @escaping (String, [Any], UInt64?) -> Void = { _, _, _ in },
                activation: @escaping (String, [Any], String?) -> [AnyHashable: Any] = { _, _, _ in [:] },
                wake: @escaping (String, [Any], String, @escaping (String) -> Void) -> Void = { _, _, _, _ in },
                wakes: ExactWakes = ExactWakes { _, _ in },
                transfers: ExactTransfers = ExactTransfers { _, _ in nil },
                pads: ExactPads? = nil,
                after: @escaping (Double, Bool, @escaping () -> Void) -> () -> Void = { ms, _, body in
                    let work = DispatchWorkItem(block: body)
                    DispatchQueue.main.asyncAfter(deadline: .now() + ms / 1000, execute: work)
                    return work.cancel
                },
                regions: ExactRegions = ExactRegions { _, _ in nil },
                push: ExactPushRegistration = ExactPushRegistration { nil },
                calls: ExactCallsCarrier = ExactCallsCarrier { _, _ in nil },
                hostEvents: ExactHostEvents = ExactHostEvents { _ in [] },
                expireWake: @escaping (String) -> Void = { _ in },
                state: @escaping ([String: Any]) -> Void = { _ in }, config: [String: Any] = [:]) {
        self.agent = agent; self.session = session; self.hostSession = hostSession; self.label = label ?? session
        credentials = ExactCredentialMembers.table(session)
        let scratch = URL(fileURLWithPath: NSTemporaryDirectory(), isDirectory: true)
        self.data = data ?? scratch; self.cache = cache ?? scratch; self.temporary = temporary ?? scratch
        changedFn = changed; logFn = log; nowFn = now
        self.tracks = tracks; fileFn = file; directoryFn = directory; replaceDirectoryFn = replaceDirectory; assetFn = asset
        self.audioSession = audioSession; pictureFn = picture
        self.surfaces = surfaces; orientationFn = orientation; viewFn = view; invokeFn = invoke
        emitFn = emit; activationFn = activation; wakeFn = wake; self.wakes = wakes; self.transfers = transfers
        self.pads = pads; afterFn = after; self.regions = regions; self.push = push; self.calls = calls; self.hostEvents = hostEvents; expireWakeFn = expireWake; stateFn = state
        self.config = config
    }

    /// `body` once, `ms` later on the session's clock: the agent's under the
    /// agent, where a seek runs it at its own instant, so a drive repeats.
    /// Call what it returns to cancel it first. Main thread.
    @discardableResult
    public func after(_ ms: Double, _ body: @escaping () -> Void) -> () -> Void { afterFn(ms, false, body) }

    /// Coalesce a refresh across an agent seek: run at the next clock instant
    /// at or past the deadline, before pending package reads are dispatched,
    /// without adding a stop or advancing settlement.
    /// On the live clock this waits as `after` does. Main thread.
    @discardableResult
    public func after(_ ms: Double, coalescing: Bool, _ body: @escaping () -> Void) -> () -> Void { afterFn(ms, coalescing, body) }

    /// Raise the interface's wake event `name` with `args` for the platform
    /// object `id` (LLP 1133.017 D8): the events of one id are one wake, run
    /// with the wake's origin, and `ended` hears its outcome once:
    /// `completed`, `expired`, `superseded`, `refused`, or `unheard` when no
    /// handler hears the event. `ExactWake.raise` names the id itself.
    /// Main thread.
    public func wake(_ name: String, _ args: [Any], id: String, ended: @escaping (String) -> Void = { _ in }) {
        wakeFn(name, args, id, ended)
    }

    /// The platform expired the wake raised as `id` before its budget ran
    /// out: it expires now, or ends `expired` unrun if it had not begun, and
    /// its `ended` hears `expired`. `ExactWake` says this itself when the
    /// host's task expires. Main thread.
    public func expireWake(id: String) { expireWakeFn(id) }

    /// Raise the interface's event `name` with `args` (LLP 1133.004 D6):
    /// delivered in order, once, with the device's origin. Any thread.
    public func emit(_ name: String, _ args: [Any], registration: UInt64? = nil) { emitFn(name, args, registration) }

    /// The `userInfo` entry for a notification the implementation posts
    /// whose opening raises event `name` with `args`, or opens `navigate`
    /// (LLP 1133.004 D6, D7): the host's notification delegate reads it and
    /// raises the event, a person's activation, on the session that posted
    /// it. Empty, and a line in the journal, for `args` that are not JSON.
    /// `chosen` is the argument, an object, that a declared action the
    /// person chose writes its `action` and `reply` into (stage 2).
    public func activation(_ name: String, _ args: [Any], navigate: String? = nil, chosen: Int? = nil) -> [AnyHashable: Any] {
        var info = activationFn(name, args, navigate)
        if let chosen, var entry = info["exact"] as? [String: Any] {
            entry["chosen"] = chosen
            info["exact"] = entry
        }
        return info
    }

    /// The app's handler `handler` run for the work `handle` names (LLP
    /// 1133.016 D15 item 1): one a call that made the handle listed, run by
    /// the runner as a fresh answer whose origin is at most `tool`. `reply`
    /// gets `{"text": JSON}` or `{"error", "message"}`, on the main thread.
    public func invoke(_ handle: String, _ handler: String, _ args: [String: Any], reply: @escaping ([String: Any]) -> Void) {
        invokeFn(handle, handler, args, reply)
    }

    /// A picture of the interface's `img` scheme or a published image file
    /// changed: the host reloads its image and canvas handles.
    public func pictureChanged(_ source: String) { pictureFn(0, source) }
    /// A picture the app may no longer read (D2): the host clears it from
    /// every `img` that shows it and from its cache, cancels its loads and
    /// drops a later reply to them; each such `img` fires `error`. A load
    /// after `pictureChanged(source)` asks again.
    public func revokePicture(_ source: String) { pictureFn(1, source) }


    /// The angle of the session's window, as the web's `screen.orientation.angle`
    /// (0, 90, 180, 270; LLP 1133.013 D12 item 4): the window scene's interface
    /// orientation on iOS, 0 on the Mac. `orientation(_:)` is told each change.
    public var orientation: Double { orientationFn() }

    /// The session's own root view (LLP 1133.027 D17 item 3), which a
    /// package's hosted views go under: in the sample host, its pane. Nil
    /// while the session's view is in no window. Main thread.
    public var view: ExactPackagePlatformView? {
        guard let view = viewFn(), view.window != nil else { return nil }
        return view
    }

    /// Where the session presents (LLP 1133.027 D17 item 3): its window, key
    /// or not, since a sheet for a window behind another belongs in that
    /// window; nil while the session's view is in no window. A package
    /// presents in its own session rather than the key window's.
    public var presentation: ExactPresentation? { view.flatMap(ExactPresentation.init) }

    /// The file an admitted `app:/` path names (LLP 1133.009 D10 item 4):
    /// the session's own directories, a scratch tree under the agent.
    /// Admission has checked the path against the calling source's grants.
    /// A destination may be missing; an existing destination must be a regular
    /// file, and existing parts must lead through no symbolic link.
    public func file(_ path: String) -> URL? { fileFn(path) }

    /// The directory an admitted `app:/` path names. A package may create,
    /// fill or empty it, but an existing regular file or symbolic link is
    /// refused.
    public func directory(_ path: String) -> URL? { directoryFn(path) }

    /// Empty and recreate an admitted package output directory, returning a
    /// descriptor-backed writer. Replacing any component after admission
    /// cannot redirect its removal or writes.
    public func replaceDirectory(_ path: String) -> ExactPackageDirectory? {
        replaceDirectoryFn(path).map(ExactPackageDirectory.init)
    }

    /// A readable file URL for an app asset under `assets/` in the running generation (LLP 1067.001 D1, D5).
    public func asset(_ path: String) -> URL? { assetFn(path) }

    /// Under the agent, what the implementation discloses of its own objects
    /// for `state.extensions` (LLP 1133.008 D8 item 9): listed as its
    /// `implementation`, each field replacing the one of its name said
    /// before. Nothing outside the agent. Main thread.
    public func state(_ fields: [String: Any]) { stateFn(fields) }

    /// The readers of `topic` are asked again (LLP 1016.002).
    public func changed(_ topic: String) { changedFn(topic) }
    /// A journal line in a development build; nothing in a production one.
    public func log(_ line: String) { logFn(line) }
    /// The session's clock, ms: the agent's under the agent.
    public func now() -> Double { nowFn() }

    /// Whether the embedder lets the app leave for `url` (LLP 1133.024 D22
    /// item 7), `how` one of `browser` (a page shown over the app) and
    /// `external` (another app): asked before a page or a hand-off by URL
    /// opens, as `ExactSession.follow` hands a link to the delegate. The
    /// session's delegate decides (`ExactLeaveDelegate`); one that does not
    /// say lets it go. Main thread.
    public func leave(_ url: String, how: String) -> Bool {
        let ask = NSMutableDictionary(dictionary: ["url": url, "how": how])
        if let view = viewFn() { ask["view"] = view }
        NotificationCenter.default.post(name: Notification.Name("exact.leave"), object: ask)
        return ask["allow"] as? Bool ?? true
    }

    /// Hold warm OTA replacements (`"app"`) while an active call, recording,
    /// capture track, or dictation owned by this package is running (LLP 1030.003 D5).
    /// Always release (`held: false`) on end and `deinit`. Main thread.
    public func holdReplacement(_ held: Bool, key: String) {
        NotificationCenter.default.post(
            name: Notification.Name("exact.replacement.hold"),
            object: ["session": label, "key": key, "held": held] as [String: Any]
        )
    }
}

/// The session's window (`ExactPackageContext.presentation`).
public struct ExactPresentation {
    #if os(macOS)
    /// The session's window. Session windows have no content view controller.
    public let window: NSWindow
    init?(_ view: NSView) {
        guard let window = view.window else { return nil }
        self.window = window
    }
    #else
    /// The session's window and its scene.
    public let window: UIWindow
    public let scene: UIWindowScene
    /// The window's root view controller, to present over the app from. A
    /// view's own controller is `ExactPackageView.controller`, never a child
    /// of this one.
    public let rootViewController: UIViewController
    init?(_ view: UIView) {
        guard let window = view.window, let scene = window.windowScene, let root = window.rootViewController else { return nil }
        self.window = window; self.scene = scene; rootViewController = root
    }
    #endif
}

/// A package's implementation class: what the adapter calls. Only `init`,
/// `later` and `call` are required; the rest do nothing unless the
/// implementation has something to do.
public protocol ExactPackage: AnyObject {
    init(context: ExactPackageContext)
    /// A source's read or a send, by its declared name, with the keyword
    /// arguments the call wrote; `reply` once. Under the agent, `preferred`
    /// is the agent's value for the name, which the runner also lays over
    /// the answer (LLP 1133.009 D10 item 11). An answer that is not an
    /// object (a list, a `bool`, or `NSNull()` for an absent `option`) is
    /// replied as `["exact:answer": value]`, a key no shape's field can take.
    func later(_ name: String, _ args: [String: Any], preferred: Any?, reply: @escaping ([String: Any]) -> Void)
    /// A synchronous form, answered now (LLP 1133.002 D14).
    func call(_ name: String, _ args: [String: Any]) throws -> [String: Any]
    /// Live source `name` has no reader left: stop what it started (LLP 1133.002 D5).
    func release(_ name: String)
    /// No reader of live source `name` reads it with `args` any longer (LLP
    /// 1133.009 D10 item 12); a reader asked again has its new arguments
    /// first.
    func release(_ name: String, args: [String: Any])
    /// The agent's preferred values for this interface's names, by name,
    /// when bound under the agent and whenever one changes.
    func preferred(_ values: [String: Any])
    /// Handles a reply carried that the runner dropped: never the app's (LLP
    /// 1133.009 D10 item 10).
    func dispose(_ ids: [String])
    /// The send numbered `request` (`context.request` when it was asked) was
    /// let go: stop its work, whose reply no one reads (LLP 1133.016 D15 item 2).
    func cancel(_ request: Int)
    /// The app went to the foreground or left it.
    func foreground(_ shown: Bool)
    /// The session ends: finish what must be finished, then `done`; the
    /// host waits a second at most (LLP 1133.009 D10 item 1).
    func destroy(_ done: @escaping () -> Void)
    /// Make view `tag`, one of the package's `views`, for node `id` of this
    /// session: the id its `displayed` and `bound` reports name (LLP 1133.008
    /// D8 item 1). A report can come before the view is made, since the
    /// host attaches views after first pixel.
    func view(_ tag: String, id: String, props: [String: String], events: ExactPackageEvents) throws -> ExactPackageView
    /// View `id`'s displayed state changed, by the origin of the commit that
    /// changed it (`app`, `tool` or `wake`; LLP 1133.008 D8 item 2).
    func displayed(_ id: String, _ shown: Bool, origin: String)
    /// Prop `prop`, which the declaration marks as binding a device, changed
    /// on view `id`, by the origin of the commit that changed it; the value
    /// reaches the view as its props do.
    func bound(_ id: String, _ prop: String, origin: String)
    /// A picture of the interface's `img` scheme (LLP 1133.019 D2, D11 item
    /// 1), admitted by the runner: `source` drawn for a box of `width` by
    /// `height` device pixels at `fit` (`object-fit`'s word), upright.
    /// `owned`: let through as the app's own item only (D6). `reply` once,
    /// on any thread, with the image or an error's code.
    func image(_ source: String, width: Int, height: Int, fit: String, owned: Bool, reply: @escaping (CGImage?, String?) -> Void)
    /// The runner's permission states for this interface, by name, when
    /// bound under the agent and whenever one changes.
    func permissions(_ states: [String: String])
    /// The canvases of `surface`, which this implementation's input feeds,
    /// were displayed or hidden, by the origin of the commit that did it (LLP
    /// 1133.013 D6, D12 item 3). The lease: hidden, the input pauses; shown
    /// by an `app` commit, it resumes; shown by a `tool`'s or a `wake`'s, it
    /// stays paused. A start on a hidden canvas is told this before the start.
    func displayed(surface: String, _ shown: Bool, origin: String)
    /// The session window's angle changed (`ExactPackageContext.orientation`).
    func orientation(_ angle: Double)
    /// The host ran the app for this implementation's due wake requests
    /// (`context.wakes`, LLP 1133.017 D8): raise their events, then `done`.
    func woke(_ wake: ExactWake)
}

/// The retained result of a package library's C factory. The shared seam owns
/// this box so an existential's layout never crosses the C entry itself.
public final class ExactPackageImplementation {
    public let package: any ExactPackage
    public let authenticator: (any ExactAuthenticator)?
    public init(_ package: any ExactPackage, authenticator: (any ExactAuthenticator)? = nil) {
        self.package = package
        self.authenticator = authenticator
    }
}

public extension ExactPackage {
    func call(_ name: String, _ args: [String: Any]) throws -> [String: Any] { ["error": "NotSupportedError"] }
    func release(_ name: String) {}
    func release(_ name: String, args: [String: Any]) {}
    func preferred(_ values: [String: Any]) {}
    func dispose(_ ids: [String]) {}
    func cancel(_ request: Int) {}
    func foreground(_ shown: Bool) {}
    func destroy(_ done: @escaping () -> Void) { done() }
    func view(_ tag: String, id: String, props: [String: String], events: ExactPackageEvents) throws -> ExactPackageView {
        throw ExactPackageRefusal("\(type(of: self)) serves no view \(tag)")
    }
    func displayed(_ id: String, _ shown: Bool, origin: String) {}
    func bound(_ id: String, _ prop: String, origin: String) {}
    func image(_ source: String, width: Int, height: Int, fit: String, owned: Bool, reply: @escaping (CGImage?, String?) -> Void) {
        reply(nil, "NotSupportedError")
    }
    func permissions(_ states: [String: String]) {}
    func displayed(surface: String, _ shown: Bool, origin: String) {}
    func orientation(_ angle: Double) {}
    func woke(_ wake: ExactWake) { wake.done(success: true) }
}

// MARK: wakes (LLP 1133.017 D8)

/// The host's wake requests, kept in its defaults across launches. The
/// host keeps the platform's entry points, which must exist before any
/// package loads: on iOS one `BGAppRefreshTask` and the two
/// `BGProcessingTask` identifiers, each request submitted at the soonest
/// time asked of it; on the Mac a scheduler per request. A due request is
/// handed to the implementation that asked as `woke(_:)`, once.
public final class ExactWakes {
    private let requestFn: (String, [String: Any]?) -> Void
    public init(_ request: @escaping (String, [String: Any]?) -> Void) { requestFn = request }
    /// A wake for `key` at `at` or later (the session clock, ms): `refresh`
    /// (iOS's 30 s) or `processing` (minutes, while the device is idle),
    /// with a network connection and, if asked, external power. A request
    /// for a key replaces the last.
    public func request(kind: String, at: Double, key: String, network: Bool = true, power: Bool = false) {
        requestFn(key, ["kind": kind, "at": at, "network": network, "power": power])
    }
    /// No wake for `key`.
    public func cancel(key: String) { requestFn(key, nil) }
}

/// The app's own shortcuts on its icon's menu, after the manifest's (LLP
/// 1133.023 D3), which the host keeps and shows: iOS's quick actions, the
/// Mac's Dock menu. It survives a launch with no package loaded.
public final class ExactShortcutStore {
    /// The list replaced by `items`, each as the interface's `ShortcutItem`.
    public func set(_ items: [[String: Any]]) {
        NotificationCenter.default.post(name: Notification.Name("exact.shortcuts.set"), object: ["items": items] as NSDictionary)
    }
}

/// The content index's mirror, which the host keeps in the app's container
/// and tells Spotlight the difference of (LLP 1133.023 D4). Each entry is the
/// interface's `ContentDescription`. A change answers nil, or the web's
/// name for its refusal (`QuotaExceededError`, `TypeError`), and
/// `NotSupportedError` in a build that did not link the index, which
/// `@exact/search-index`'s names select.
public final class ExactContentIndexStore {
    private func post(_ name: String, _ body: [String: Any]) -> NSMutableDictionary {
        let body = NSMutableDictionary(dictionary: body)
        NotificationCenter.default.post(name: Notification.Name("exact.contentIndex." + name), object: body)
        return body
    }
    private func change(_ name: String, _ body: [String: Any]) -> String? {
        let answer = post(name, body)
        return answer["taken"] == nil ? "NotSupportedError" : answer["error"] as? String
    }
    /// The entries of `kind` replaced by `entries`, in their order.
    public func set(kind: String?, entries: [[String: Any]], within: Any? = nil) -> String? {
        change("set", ["kind": kind as Any, "entries": entries, "within": within ?? NSNull()])
    }
    public func add(_ entry: [String: Any], within: Any? = nil) -> String? { change("add", ["entry": entry, "within": within ?? NSNull()]) }
    @discardableResult public func delete(id: String) -> String? { change("delete", ["id": id]) }
    /// Every entry, in the order the app set them.
    public var entries: [[String: Any]] {
        get throws {
            let answer = post("entries", [:])
            if let error = answer["error"] as? String { throw NSError(domain: error, code: 1) }
            return answer["entries"] as? [[String: Any]] ?? []
        }
    }
}

public final class ExactWidgetPlacements {
    public static let changed = Notification.Name("exact.widgets.placementsChanged")
    public func answer(kind: String, reply: @escaping ([String: Any]) -> Void) {
        let body = NSMutableDictionary(dictionary: ["kind": kind, "reply": reply])
        NotificationCenter.default.post(name: Notification.Name("exact.widgets.placed"), object: body)
        if body["taken"] == nil { reply(["readAt": NSNull(), "placements": [Any]()]) }
    }
}

/// The host's background `URLSession`s and their durable records (LLP
/// 1133.017 D10), which outlive the process: a registration's requests run
/// while the app is suspended or terminated, and when they have all ended
/// the host offers the registration to the implementation that started it
/// as `woke(_:)` of kind `transfer`, its key the registration's id, until
/// it is retired.
public final class ExactTransfers {
    private let callFn: (String, [String: Any]) -> Any?
    public init(_ call: @escaping (String, [String: Any]) -> Any?) { callFn = call }
    /// Start registration `id`: each request `{url, method, headers,
    /// bodyFrom, form, saveTo}`. The host copies `bodyFrom` or streams the ordered
    /// `form` parts into the upload snapshot. Each file part names an `app:/` file in `from`.
    /// `saveTo` kept as given; past `downloadTotal` bytes received it fails.
    /// Nil, or the error's name (`TypeError` for an id in flight or a bad
    /// request). The host posts `exact.transfers.changed` `{package, id}` as
    /// its bytes move and when it ends.
    public func start(id: String, requests: [[String: Any]], discretionary: Bool = false, downloadTotal: Int64? = nil) -> String? {
        var args: [String: Any] = ["id": id, "requests": requests, "discretionary": discretionary]
        if let downloadTotal { args["downloadTotal"] = downloadTotal }
        return callFn("start", args) as? String
    }
    /// Cancel its requests in flight; false when none is.
    public func abort(id: String) -> Bool { callFn("abort", ["id": id]) as? Bool ?? false }
    /// Delete its record and the response files the host kept.
    public func retire(id: String) { _ = callFn("retire", ["id": id]) }
    /// `{id, uploadTotal, uploaded, downloadTotal, downloaded, result,
    /// failureReason, records: [{index, url, status, contentType, path?,
    /// location?, saveTo?, bodyLost}], apple?}`, never a header or a query.
    public func record(id: String) -> [String: Any]? { callFn("record", ["id": id]) as? [String: Any] }
    /// This implementation's registrations not retired.
    public var ids: [String] { callFn("ids", [:]) as? [String] ?? [] }
}

/// The host's region carrier (LLP 1133.021 D14): one `CLMonitor` the host
/// makes again at launch, before a package loads, whenever its store holds
/// a region, and the store, which is the truth. A crossing is written to
/// the store as the region's undelivered transition, then offered to the
/// implementation that added the region as `woke(_:)` of kind `region`, its
/// keys the regions' names; a transition stays until `delivered(name:pending:)`,
/// and is offered again at each later launch. macOS hears crossings only
/// while the app runs.
public final class ExactRegions {
    private let callFn: (String, [String: Any]) -> Any?
    public init(_ call: @escaping (String, [String: Any]) -> Any?) { callFn = call }
    /// Watch a circle of `radius` metres around the coordinate as `name`,
    /// replacing a region of that name. Nil, or the error's name.
    public func add(name: String, latitude: Double, longitude: Double, radius: Double) -> String? {
        callFn("add", ["name": name, "latitude": latitude, "longitude": longitude, "radius": radius]) as? String
    }
    /// Stop watching `name`, and forget its undelivered transition.
    public func remove(name: String) { _ = callFn("remove", ["name": name]) }
    /// This implementation's regions: `{name, latitude, longitude, radius, inside?}`.
    public func list() -> [[String: Any]] { callFn("list", [:]) as? [[String: Any]] ?? [] }
    /// The undelivered transition of `name`: `{event: "enter"|"leave", timestamp}`, ms since the epoch.
    public func pending(name: String) -> [String: Any]? { callFn("pending", ["name": name]) as? [String: Any] }
    /// The transition `pending` read was delivered: the store forgets it,
    /// unless a later crossing has replaced it.
    public func delivered(name: String, pending: [String: Any]) {
        _ = callFn("delivered", ["name": name, "event": pending["event"] ?? NSNull(), "timestamp": pending["timestamp"] ?? NSNull()])
    }
}

/// The app's remote-notification registration (LLP 1133.004 §9 P3): the
/// system answers `registerForRemoteNotifications()` on the app delegate,
/// which forwards the answer to the host, and the host keeps the last one.
/// The host never registers; the implementation does. Each answer is posted
/// as `changed` on the main thread, its `userInfo` what `current` reads.
public final class ExactPushRegistration {
    public static let changed = Notification.Name("exact.push.changed")
    private let readFn: () -> [String: Any]?
    public init(_ read: @escaping () -> [String: Any]?) { readFn = read }
    /// `{token?, error?, answers}`: the last device token in lowercase hex,
    /// or the last failure's message, and how many answers this process had.
    public var current: [String: Any] { readFn() ?? ["answers": 0] }
}

#if os(iOS)
/// Sticky synchronous CallKit audio lifecycle events delivered to app-own call
/// transports (e.g. WebRTC `RTCAudioSession` with `useManualAudio = true`; LLP 1133.033 D12).
public enum ExactCallAudioEvent {
    case activated(AVAudioSession)
    case deactivated(AVAudioSession)
    case reset
}
#endif

/// Bridge to the host-owned CallKit & VoIP PushKit carrier (`ExactCalls`, LLP 1133.033 D9, D12).
public final class ExactCallsCarrier {
    public static let pushTokenChanged = Notification.Name("exact.calls.pushToken")
    private let callFn: (String, [String: Any]) -> Any?
    public init(_ call: @escaping (String, [String: Any]) -> Any?) { callFn = call }
    @discardableResult
    public func call(_ op: String, _ args: [String: Any] = [:]) -> Any? { callFn(op, args) }
    #if os(iOS)
    /// Observe CallKit `AVAudioSession` activation/deactivation/reset synchronously.
    /// Immediately replays `.activated(session)` when call audio is already live.
    public static func observeAudio(_ handler: @escaping (ExactCallAudioEvent) -> Void) -> ExactSubscription {
        let wrapped: (String, AVAudioSession?) -> Void = { kind, session in
            switch kind {
            case "activated": if let session { handler(.activated(session)) }
            case "deactivated": if let session { handler(.deactivated(session)) }
            case "reset": handler(.reset)
            default: break
            }
        }
        let box = NSMutableDictionary(dictionary: ["op": "observeAudio", "handler": wrapped])
        NotificationCenter.default.post(name: Notification.Name("exact.calls"), object: box)
        return ExactSubscription((box["reply"] as? () -> Void) ?? {})
    }
    public func observeAudio(_ handler: @escaping (ExactCallAudioEvent) -> Void) -> ExactSubscription {
        Self.observeAudio(handler)
    }
    #endif
}

/// The host events the app's delegates received for one session (LLP
/// 1133.001.000 D2): a call such as an accepted iCloud share, which the host
/// holds from launch until the implementation that declares the event in
/// `"hostEvents"` takes it, even when it came before the module loaded. Each
/// payload is the system's object (a `CKShare.Metadata`), which the
/// implementation casts. Each later delivery is posted as `arrived`, its
/// `userInfo` `{event, session}`; a test posts `deliver` with `{event,
/// payload, session?}` (an `NSDictionary`) as the system would deliver one.
public final class ExactHostEvents {
    public static let arrived = Notification.Name("exact.hostEvents.arrived")
    public static let deliver = Notification.Name("exact.hostEvents.deliver")
    private let takeFn: (String) -> [NSObject]
    public init(_ take: @escaping (String) -> [NSObject]) { takeFn = take }
    /// What is held of `event` for this session, in arrival order, removed
    /// from the host's mailbox. Any thread.
    public func take(_ event: String) -> [NSObject] { takeFn(event) }
}

/// A wake the host was given for an implementation's due requests.
public final class ExactWake {
    /// `refresh`, `processing`, `transfer`, or `region`.
    public let kind: String
    /// The keys of the requests now due.
    public let keys: [String]
    /// When the platform ends the wake (ms since the epoch), when known.
    public let deadline: Double?
    /// The platform's own object: the `BGTask` on iOS, nil on the Mac.
    public let platform: AnyObject?
    private let raiseFn: (String, [Any], @escaping (String) -> Void) -> Void
    private var doneFn: ((Bool) -> Void)?
    public init(kind: String, keys: [String], deadline: Double?, platform: AnyObject?,
                raise: @escaping (String, [Any], @escaping (String) -> Void) -> Void, done: @escaping (Bool) -> Void) {
        self.kind = kind; self.keys = keys; self.deadline = deadline; self.platform = platform
        raiseFn = raise; doneFn = done
    }
    /// Raise one declared wake event; `ended` hears its outcome.
    public func raise(_ event: String, _ args: [Any], ended: @escaping (String) -> Void) { raiseFn(event, args, ended) }
    /// Every event this wake raised has ended: the host completes the
    /// platform's task once each implementation it woke is done. Once.
    public func done(success: Bool) { let d = doneFn; doneFn = nil; d?(success) }
    /// The host's due wake as the composed adapter hears it; each event
    /// raised is a wake of its own id. When the host says the platform
    /// expired its task (`exact.wakes.expired` with this wake's token), each
    /// event raised that has not ended expires.
    public convenience init(_ wake: [String: Any], context: ExactPackageContext, done: @escaping (Bool) -> Void) {
        var open: Set<String> = []
        var observer: NSObjectProtocol?
        self.init(kind: wake["kind"] as? String ?? "refresh", keys: wake["keys"] as? [String] ?? [], deadline: wake["deadline"] as? Double,
                  platform: wake["task"] as AnyObject?,
                  raise: { [context] event, args, ended in
                      let id = UUID().uuidString
                      open.insert(id)
                      context.wake(event, args, id: id) { outcome in open.remove(id); ended(outcome) }
                  },
                  done: { success in
                      if let o = observer { NotificationCenter.default.removeObserver(o); observer = nil }
                      done(success)
                  })
        guard let token = wake["token"] as? String else { return }
        observer = NotificationCenter.default.addObserver(forName: Notification.Name("exact.wakes.expired"), object: nil, queue: .main) { [context] note in
            guard (note.object as? [String: Any])?["token"] as? String == token else { return }
            for id in open { context.expireWake(id: id) }
        }
    }
}

// MARK: canvas inputs (LLP 1133.013 D6, D12 item 3)

/// The session's canvases, as an implementation feeds them.
public final class ExactSurfaces {
    public typealias Open = (_ surface: String) -> ExactSurfaceInput?
    private let open: Open
    public init(_ open: @escaping Open) { self.open = open }
    /// The input of surface `surface`'s canvas: the host drains what is
    /// written there into the live canvas of that surface once a display
    /// frame, before the frame's input reaches its module, every sample in
    /// order. Nil when the session places no canvas of that surface, or the
    /// host feeds none (an older host, one with no GPU module).
    public func input(surface: String) -> ExactSurfaceInput? { open(surface) }
}

/// A canvas's input that an implementation writes (`ExactSurfaces.input`).
/// Main thread. The host keeps about a second at the fastest rate a phone
/// samples; past it the oldest samples go, and the next sample of their
/// sensor delivered counts them in its `dropped`.
public final class ExactSurfaceInput {
    public typealias Write = (_ sensor: String, _ values: [Double], _ dropped: Int, _ at: Double, _ ended: Bool) -> Void
    public let surface: String
    private let write: Write
    public init(surface: String, write: @escaping Write) { self.surface = surface; self.write = write }
    /// One sample of `sensor` (a Generic Sensor name: `gravity`,
    /// `gyroscope`, …): x, y, z, and w for an orientation's quaternion, in
    /// the frame the input asked for; finite. `dropped` counts the samples
    /// lost before it (a pause); `at` is the session clock's time (ms) when
    /// it was taken, which also stamps the canvas's keys and touches.
    public func sample(_ sensor: String, _ values: [Double], dropped: Int = 0, at: Double) {
        write(sensor, values, dropped, at, false)
    }
    /// The input of `sensor` ended (`stopSensorInput`, the canvas gone): its
    /// last sample no longer stands.
    public func end(_ sensor: String, at: Double) { write(sensor, [], 0, at, true) }
}

// MARK: the authenticator entry (LLP 1133.010 D13)

/// What an implementation serves when its interface declares an
/// `authenticator`: the host's presence backend asks it for the person's
/// check before reading a locked keychain item, in this process. The sheet
/// has one owner, the implementation, with one permission history and one
/// origin rule; the item and its bytes stay the host's.
public protocol ExactAuthenticator: AnyObject {
    /// Evaluate `accessControl` for the use of its item, showing the
    /// platform's sheet with `reason`, already translated. `policy` is the
    /// grant line's words after the name (`user-presence optional`);
    /// `origin` who made the call (`app`, `tool`, `wake`). `reply` once, on
    /// the main thread: the evaluated context (an `LAContext`), which the
    /// host reads the item with and then invalidates, or a failure
    /// `{"error": code, "message": text}` in the interface's codes.
    func evaluate(accessControl: SecAccessControl, reason: String, policy: String, origin: String,
                  reply: @escaping (AnyObject?, [String: Any]?) -> Void)
}

// MARK: tracks (LLP 1133.009 D3, D6, D10 item 6)

/// Why a track call failed: a `DOMException` name, as answered.
public struct ExactTrackError: Error {
    public let code: String
    public init(_ code: String) { self.code = code }
}

/// What a subscription returns: `cancel()` leaves, once.
public final class ExactSubscription {
    private var leave: (() -> Void)?
    public init(_ leave: @escaping () -> Void) { self.leave = leave }
    public func cancel() { let l = leave; leave = nil; l?() }
}

/// A track or a stream in the table. A track's `owner` is the
/// implementation that opened it; a stream lists its tracks.
public final class ExactTrackEntry {
    public let id: String, kind: String, tracks: [String]
    public weak var owner: ExactTrackOwner?
    /// A track's state as `mediaStreamTrack` answers it (`muted`,
    /// `readyState`, `settings`, …), for a package that consumes it.
    public var state: (() -> [String: Any])?
    /// A video track's running capture, while its lease is held (LLP
    /// 1133.008 D3, D8 item 3); nil otherwise and under the agent.
    public var video: (() -> ExactVideoSource?)?
    /// The session clock when getUserMedia opened this track.
    public var startedAt: Double?
    /// Under the agent, where no capture exists: the picture a viewfinder of
    /// the track draws, upright and unmirrored, which an observer analyses as
    /// each frame (LLP 1133.027 D17 item 2). The camera package sets it.
    public var picture: CGImage? {
        didSet {
            if oldValue !== picture {
                for notify in Array(pictureObservers.values) {
                    do { try notify() }
                    catch { NSLog("exact: track %@ picture observer: %@", id, String(describing: error)) }
                }
            }
        }
    }
    private var pictureObservers: [UUID: () throws -> Void] = [:]
    /// A thrown error is logged; remaining observers still run.
    public func observePicture(_ changed: @escaping () throws -> Void) -> ExactSubscription {
        let id = UUID()
        pictureObservers[id] = changed
        return ExactSubscription { [weak self] in self?.pictureObservers[id] = nil }
    }
    public init(id: String, kind: String, tracks: [String] = [], owner: ExactTrackOwner? = nil) {
        self.id = id; self.kind = kind; self.tracks = tracks; self.owner = owner
    }
}

/// The implementation that opened a track: it decides whether a consumer
/// joining takes the track's lease (D6), and tells it the track's changes.
public protocol ExactTrackOwner: AnyObject {
    /// `consumer` joins track `id`; `start` is an explicit start, which
    /// reopens an idle track; `origin` is `app`, `tool`, `wake` or `press`.
    func subscribe(_ id: String, _ consumer: ExactTrackConsumer, start: Bool, cause: ExactTrackCause) throws -> ExactSubscription
    /// `observer` joins track `id` as an output that is not a consumer (LLP
    /// 1133.027 D17 item 1): told what a consumer is told, attaching its
    /// outputs through the same `configure`, but it never takes, holds or
    /// reopens the lease and never counts as a consumer.
    func observe(_ id: String, _ observer: ExactTrackConsumer) throws -> ExactSubscription
}

public extension ExactTrackOwner {
    func observe(_ id: String, _ observer: ExactTrackConsumer) throws -> ExactSubscription { throw ExactTrackError("NotSupportedError") }
}

/// A consumer of a track: a recorder, a level, a hatch's tap. Main thread.
public protocol ExactTrackConsumer: AnyObject {
    /// The capture runs: its source, or nil under the agent (no device).
    func live(_ source: ExactAudioSource?)
    /// A video track's capture runs: its source, or nil under the agent.
    func live(video source: ExactVideoSource?)
    /// The track is muted: `idle`, `interrupted`, `background`, `silenced`, …
    func muted(_ reason: String)
    func unmuted()
    /// The track ended; nothing more follows.
    func ended()
}

public extension ExactTrackConsumer {
    func live(_ source: ExactAudioSource?) {}
    func live(video source: ExactVideoSource?) {}
}

/// A running camera capture (LLP 1133.008 D3, D8 item 3): the platform's
/// capture graph, which a consumer attaches outputs to rather than reading
/// frames. A video track's consumer is told `live(video:)` instead of
/// `live(_:)`, with nil under the agent.
public protocol ExactVideoSource: AnyObject {
    /// The capture session. A preview layer is attached to it on the main
    /// thread; inputs and outputs only inside `configure`.
    var session: AVCaptureSession { get }
    /// The camera it captures from.
    var device: AVCaptureDevice { get }
    /// Run `change` on the session's queue between `beginConfiguration()`
    /// and `commitConfiguration()`: add or remove inputs and outputs and
    /// configure their connections. With `stopped`, stop capture first and
    /// resume afterwards if it was running (intrinsic-matrix delivery must
    /// be enabled before startRunning). A change needing a stop is skipped while only passive readers
    /// hold a running session. Their preview continues. Never waited for from the main thread.
    func configure(stopped: Bool, _ change: @escaping (AVCaptureSession) -> Void)
    /// Run `work` on the session's queue, after every configuration asked
    /// before it: a capture from an output it added.
    func run(_ work: @escaping (AVCaptureSession) -> Void)
    /// A package's process object for this capture, made by `make` on first
    /// ask and kept while the capture lives (the camera's photo output).
    func shared<T: AnyObject>(_ key: String, _ make: () -> T) -> T
    /// Constraints that keep the camera (`frameRate`, `zoom`, `torch`), applied
    /// on the capture queue and reported by its tracks. Called inside `run`,
    /// completes before returning; elsewhere, queues the change.
    func apply(_ constraints: [String: Any])
    /// Focus and expose at `point`, in the device's unit square.
    func focus(at point: CGPoint)
}

public extension ExactVideoSource {
    /// Configure without stopping capture.
    func configure(_ change: @escaping (AVCaptureSession) -> Void) { configure(stopped: false, change) }
}

/// A running audio capture, which a consumer taps.
public protocol ExactAudioSource: AnyObject {
    var format: AVAudioFormat { get }
    /// `block` hears each buffer of the capture on the audio thread until
    /// the subscription is cancelled. It must not block.
    func tap(_ block: @escaping (AVAudioPCMBuffer, AVAudioTime) -> Void) -> ExactSubscription
}

/// The authority a consumer joined with. A view's cause expires when the runner
/// revokes its binding, including for a device start already waiting on a capture queue.
public final class ExactTrackCause {
    public let origin: String
    private let lock = NSRecursiveLock()
    private var live = true
    private let capture: ExactTrackCause?
    private let revocable: Bool
    public init(_ origin: String) { self.origin = origin; capture = nil; revocable = false }
    fileprivate init(_ origin: String, capture: ExactTrackCause?) { self.origin = origin; self.capture = capture; revocable = true }
    /// A continuously bound track can keep its lease across a handoff. Sample delivery still belongs to each node.
    public var holdsCapture: Bool { capture?.current ?? current }
    public var current: Bool { lock.withLock { live } }
    /// Serialize a nonblocking audio delivery with revocation. Device I/O runs outside this lock.
    public func whileCurrent(_ deliver: () -> Void) {
        if revocable { lock.withLock { if live { deliver() } } } else { deliver() }
    }
    fileprivate func revoke() { lock.withLock { live = false } }
}

/// The session's track table: tracks and streams by id.
public final class ExactTracks {
    private var entries: [String: ExactTrackEntry] = [:]
    public typealias ViewBindings = [String: [String: [String: ExactViewBinding]]]
    private struct Key: Hashable { let tag: String, id: String, prop: String }
    private struct ReaderKey: Hashable { let tag: String, prop: String, track: String }
    private struct Factory {
        let kind: String
        let make: (ExactViewBinding) -> ExactTrackConsumer
    }
    private struct Binding {
        let fact: ExactViewBinding
        let cause: ExactTrackCause
    }
    private final class Slot {
        var binding: Binding?
        var factory: Factory?
        var reader: ExactTrackConsumer?
        var subscription: ExactSubscription?
        var presentation: Presentation?

        func retire() -> ExactSubscription? {
            guard let reader else { return nil }
            let subscription = self.subscription
            self.reader = nil; self.subscription = nil; binding = nil; factory = nil
            presentation?.show(nil)
            return ExactSubscription { subscription?.cancel(); reader.ended() }
        }
    }
    private final class Presentation {
        let value: String?, kind: String
        let make: (ExactViewBinding) -> ExactTrackConsumer
        let show: (ExactTrackConsumer?) -> Void
        init(_ value: String?, _ kind: String, _ make: @escaping (ExactViewBinding) -> ExactTrackConsumer,
             _ show: @escaping (ExactTrackConsumer?) -> Void) {
            self.value = value; self.kind = kind; self.make = make; self.show = show
        }
    }
    private var bindings: [Key: Binding] = [:]
    private var captures: [ReaderKey: ExactTrackCause] = [:]
    private var slots: [Key: Slot] = [:]
    private var needsApply = false, ended = false

    /// Record the commit while the owner waits. Package and device callbacks run after it returns.
    public func commitViewBindings(_ next: ViewBindings) -> (() -> Void)? {
        guard !ended else { return nil }
        let previous = captures
        var held: [ReaderKey: ExactTrackCause] = [:]
        var changed = false
        for (key, old) in bindings where old.fact != next[key.tag]?[key.id]?[key.prop] {
            old.cause.revoke()
            slots[key]?.presentation?.show(nil)
            bindings[key] = nil
            changed = true
        }
        for (tag, nodes) in next {
            for (id, props) in nodes {
                for (prop, fact) in props {
                    let key = Key(tag: tag, id: id, prop: prop)
                    let group = ReaderKey(tag: tag, prop: prop, track: fact.value)
                    if fact.origin == "app", held[group] == nil {
                        held[group] = previous[group] ?? ExactTrackCause("app")
                    }
                    if bindings[key] == nil {
                        let capture = fact.origin == "app" ? held[group] : nil
                        bindings[key] = Binding(fact: fact, cause: ExactTrackCause(fact.origin, capture: capture))
                        changed = true
                    }
                }
            }
        }
        guard changed else { return nil }
        for (key, grant) in previous where held[key] == nil { grant.revoke() }
        captures = held
        needsApply = true
        return { [weak self] in self?.applyBindings() }
    }

    private func applyBindings() {
        guard needsApply else { return }
        needsApply = false
        var leaving: [ExactSubscription] = []
        var continuing: [ReaderKey: Factory] = [:]
        for (key, slot) in slots {
            guard let old = slot.binding, !old.cause.current else { continue }
            let continuous = old.fact.origin == "app" && old.cause.holdsCapture
            if continuous {
                continuing[ReaderKey(tag: key.tag, prop: key.prop, track: old.fact.value)] = slot.factory
            }
            if let release = slot.retire() {
                if continuous { leaving.append(release) } else { release.cancel() }
            }
            if slot.presentation == nil { slots[key] = nil }
        }
        for (key, binding) in bindings where binding.fact.origin == "app" && slots[key]?.reader == nil {
            attach(key, binding, continuing: continuing[ReaderKey(tag: key.tag, prop: key.prop, track: binding.fact.value)])
        }
        for release in leaving { release.cancel() }
        for (key, binding) in bindings where binding.fact.origin != "app" && slots[key]?.reader == nil { attach(key, binding) }
    }

    public func endViewBindings() {
        guard !ended else { return }
        ended = true
        needsApply = false
        for grant in captures.values { grant.revoke() }
        captures.removeAll()
        for binding in bindings.values { binding.cause.revoke() }
        bindings.removeAll()
        for slot in slots.values { slot.retire()?.cancel() }
        slots.removeAll()
        entries.removeAll()
    }

    /// The first matching presentation subscribes. Replacing it only changes where the node draws its reader.
    public func present(_ tag: String, id: String, prop: String, value: String?, kind: String,
                        make: @escaping (ExactViewBinding) -> ExactTrackConsumer,
                        show: @escaping (ExactTrackConsumer?) -> Void) -> ExactSubscription {
        guard !ended else { return ExactSubscription {} }
        applyBindings()
        let key = Key(tag: tag, id: id, prop: prop)
        let slot = slots[key] ?? Slot()
        slots[key] = slot
        slot.presentation?.show(nil)
        let presentation = Presentation(value, kind, make, show)
        slot.presentation = presentation
        if let binding = bindings[key] { attach(key, binding) }
        return ExactSubscription { [weak self, weak slot, weak presentation] in
            guard let self, let slot, let presentation, slot.presentation === presentation else { return }
            slot.presentation = nil
            presentation.show(nil)
            if slot.reader == nil { self.slots[key] = nil }
        }
    }

    private func attach(_ key: Key, _ binding: Binding, continuing: Factory? = nil) {
        guard binding.cause.current else { return }
        let slot = slots[key] ?? Slot(), p = slot.presentation
        let fact = binding.fact
        if slot.reader == nil {
            // The runner can hand a running track to the next node before its native view exists.
            let factory = continuing ?? p.flatMap { $0.value == fact.value ? Factory(kind: $0.kind, make: $0.make) : nil }
            guard let factory, let entry = lookup(fact.value), entry.kind == factory.kind,
                  let owner = entry.owner else { p?.show(nil); return }
            let reader = factory.make(fact)
            slots[key] = slot
            slot.reader = reader; slot.binding = binding; slot.factory = factory
            do {
                let subscription = try owner.subscribe(fact.value, reader, start: false, cause: binding.cause)
                guard slot.reader === reader else { return subscription.cancel() }
                slot.subscription = subscription
            } catch {
                if slot.reader === reader { slot.retire()?.cancel() }
                return
            }
        }
        if binding.cause.current, slot.presentation === p { p?.show(slot.reader) }
    }

    public init() {}
    public func add(_ entry: ExactTrackEntry) {
        guard !ended else { return }
        entries[entry.id] = entry
    }
    public func lookup(_ id: String) -> ExactTrackEntry? { entries[id] }
    public func remove(_ id: String) { entries[id] = nil }
    public var all: [ExactTrackEntry] { Array(entries.values) }
    /// `consumer` joins track `id`, through its owner.
    public func subscribe(_ id: String, _ consumer: ExactTrackConsumer, start: Bool, origin: String = "app") throws -> ExactSubscription {
        guard !ended else { throw ExactTrackError("NotFoundError") }
        applyBindings()
        guard let entry = entries[id], let owner = entry.owner else { throw ExactTrackError("NotFoundError") }
        return try owner.subscribe(id, consumer, start: start, cause: ExactTrackCause(origin))
    }
    /// `observer` watches track `id`, through its owner, taking no lease.
    public func observe(_ id: String, _ observer: ExactTrackConsumer) throws -> ExactSubscription {
        guard !ended else { throw ExactTrackError("NotFoundError") }
        applyBindings()
        guard let entry = entries[id], let owner = entry.owner else { throw ExactTrackError("NotFoundError") }
        return try owner.observe(id, observer)
    }
}

// MARK: pads (LLP 1133.022 D4, D10 item 1)

/// The process's one pad slot table: by index, the pad's controller object
/// (`GCController`) or `NSNull`. A canvas's pads (ExactSurfaces'
/// `CanvasPads`, which cannot import this module) and a pad module both
/// number pads from it, so an index names one pad to each. It lives in the
/// main thread's dictionary, which the host and the app's module share; a
/// pad that connects takes the slot it holds, else the lowest free one, and
/// one that goes frees it. Main thread.
public final class ExactPads {
    /// Under the agent, bound or not: a pad module lists only `injected`, and
    /// never reads or moves a pad attached to the machine.
    public let driven: Bool
    /// The drive's pads (`EXACT_AGENT_PADS`, a JSON list), each `{index, id,
    /// category, vendor, pressed}`: empty outside the agent. Their motors
    /// and light are a recorder (LLP 1133.022 §10).
    public let injected: [[String: Any]]
    /// The slot table's key in `Thread.main.threadDictionary`.
    public static let key = "exact.pads"
    /// GameController's own limit is lower; this bounds a misbehaving source.
    public static let most = 16
    public init(driven: Bool = false, injected: [[String: Any]] = []) { self.driven = driven; self.injected = driven ? injected : [] }

    private static var table: NSMutableArray {
        let d = Thread.main.threadDictionary
        if let t = d[key] as? NSMutableArray { return t }
        let t = NSMutableArray()
        d[key] = t
        return t
    }

    /// `pad`'s slot, if it holds one.
    public func index(of pad: AnyObject) -> Int? {
        let t = Self.table
        return (0..<t.count).first { t[$0] as AnyObject === pad }
    }
    /// `pad`'s slot: the one it holds, else `at` when it is a slot and free,
    /// else the lowest free one; nil when all are taken.
    public func take(_ pad: AnyObject, at wanted: Int? = nil) -> Int? {
        if let held = index(of: pad) { return held }
        let t = Self.table
        let free = (0..<t.count).filter { t[$0] is NSNull }
        let slot = wanted.flatMap { w in (0..<Self.most).contains(w) && (w >= t.count || t[w] is NSNull) ? w : nil }
        let index = slot ?? free.first ?? t.count
        guard index < Self.most else { return nil }
        while t.count <= index { t.add(NSNull()) }
        t[index] = pad
        return index
    }
    /// `pad` leaves its slot: the slot it held.
    @discardableResult
    public func free(_ pad: AnyObject) -> Int? {
        guard let index = index(of: pad) else { return nil }
        Self.table[index] = NSNull()
        return index
    }
}

// MARK: the audio session (LLP 1133.009 D7, D10 item 5)

/// The process's audio session, which the host owns: a capture claims it
/// and the host composes every claim with the app's own sound.
public final class ExactAudioSession {
    public typealias Claim = (_ mode: String?, _ options: [String], _ background: Bool, _ events: @escaping (String) -> Void) -> (() -> Void)?
    private let claimFn: Claim
    /// A capture's claim returns before the session is active: start the
    /// engine on `active`, and give the claim up on `refused`. False where
    /// the host has no session to activate (macOS) or composes none.
    public let defersActivation: Bool
    public init(defersActivation: Bool, _ claim: @escaping Claim) { self.defersActivation = defersActivation; claimFn = claim }
    public convenience init(_ claim: @escaping Claim) { self.init(defersActivation: false, claim) }
    /// A capture's claim: the session records (`.playAndRecord`) while any
    /// is held. `events` hears `interrupted`, `resumed` (an interruption
    /// ended, the session active again), `reset` (media services were
    /// reset) and `route`; where `defersActivation`, also `active` (the
    /// session is active: the claim's engine may start) or `refused` (it
    /// would not activate), once. Nil when the host refused it. Release it
    /// with `cancel()`.
    ///
    /// `mode` `speech-transient`, `speech-transient-solo` or
    /// `speech-playback` is a queue's speech claim instead (LLP 1133.012 D4):
    /// the owner takes the strongest spoken type held whenever no other I/O
    /// runs, and gives the session up when the last speech claim goes. It
    /// hears the same events; `options` are not read.
    public func claim(mode: String?, options: [String], background: Bool, events: @escaping (String) -> Void) -> ExactSubscription? {
        claimFn(mode, options, background, events).map(ExactSubscription.init)
    }
    /// A call's claim (LLP 1133.033 D10): the session takes the call's
    /// configuration and is never activated by the app while any is held;
    /// the system activates it. Captures and the app's sound join it. Held
    /// for as long as any call lasts. Nil where the host has no audio
    /// session owner to compose.
    public func claimCall(video: Bool, events: @escaping (String) -> Void) -> ExactSubscription? {
        claimFn(video ? "call-video" : "call-voice", [], true, events).map(ExactSubscription.init)
    }
    /// CallKit activated (`provider(_:didActivate:)`) or deactivated the
    /// calls' session.
    public func callAudio(_ active: Bool) {
        _ = claimFn(active ? "call-activated" : "call-deactivated", [], false, { _ in })
    }
}

/// Bounded reader for Apple's CMS-wrapped XML provisioning profiles (`embedded.mobileprovision` / `embedded.provisionprofile`).
public enum ExactProvisioningProfile {
    public static let maxBytes = 1024 * 1024
    public enum ReadResult { case entitlements([String: Any]), missing, unreadable }

    public static func read(at url: URL) -> ReadResult {
        guard let handle = FileHandle(forReadingAtPath: url.path) else {
            var status = stat()
            return lstat(url.path, &status) != 0 && errno == ENOENT ? .missing : .unreadable
        }
        defer { try? handle.close() }
        guard let data = try? handle.read(upToCount: maxBytes + 1),
              let entitlements = parse(data) else { return .unreadable }
        return .entitlements(entitlements)
    }

    public static func parse(_ data: Data) -> [String: Any]? {
        guard data.count <= maxBytes, let start = data.range(of: Data("<?xml".utf8)),
              let end = data.range(of: Data("</plist>".utf8), in: start.upperBound..<data.endIndex),
              let plist = try? PropertyListSerialization.propertyList(from: data[start.lowerBound..<end.upperBound], format: nil),
              let entitlements = (plist as? [String: Any])?["Entitlements"] as? [String: Any] else { return nil }
        return entitlements
    }
}

#if os(macOS)

/// Shared by the display list and still capture (LLP 1178 D1–D3).
public enum ExactScreenGeometry {
    public static var primaryTop: CGFloat { NSScreen.screens.first?.frame.maxY ?? 0 }
    public static func id(_ screen: NSScreen) -> CGDirectDisplayID {
        (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value ?? 0
    }
    public static func flipped(_ rect: NSRect) -> [CGFloat] {
        [rect.minX, primaryTop - rect.maxY, rect.width, rect.height]
    }
    public static func record(_ screen: NSScreen) -> [String: Any] {
        let (r, a) = (flipped(screen.frame), flipped(screen.visibleFrame))
        return [
            "left": r[0], "top": r[1], "width": r[2], "height": r[3],
            "availLeft": a[0], "availTop": a[1], "availWidth": a[2], "availHeight": a[3],
            "devicePixelRatio": screen.backingScaleFactor,
            "isPrimary": NSScreen.screens.first.map(id) == id(screen),
            "isInternal": CGDisplayIsBuiltin(id(screen)) != 0, "label": screen.localizedName,
        ]
    }
    public static func client(_ screen: NSScreen, view: NSView?) -> Any {
        guard let view, let window = view.window else { return NSNull() }
        let content = window.convertToScreen(view.convert(view.bounds, to: nil))
        let r = screen.frame
        return ["x": r.minX - content.minX, "y": content.maxY - r.maxY,
                "width": r.width, "height": r.height]
    }
}

#endif
