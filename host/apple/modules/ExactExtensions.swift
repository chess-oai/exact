// Packages compile as separate Swift modules and load at first use
// (LLP 1067.000.001). ExactPackageLibrary forwards their protocol through
// this session's adapter; exactExtensions is the generated factory table.
//
// A request naming `extension` is the runner's, and goes to that
// extension's adapter, made once a session on its first use; the app's
// own module never sees it:
//
// - `{"extension", "source"|"send", "args", "preferred"?, "origin"?,
//   "request"?, "registration"?}`: a call of one of its names. `origin`
//   identifies its caller, `request` names a cancellable send and
//   `registration` identifies a live read;
// - `{"extension", "release", "args"?, "registration"?}`: a live source with
//   no reader left, or, with `args`, an argument group of one (LLP 1133.009
//   D10 item 12). A numbered release closes that registration;
// - `{"extension", "preferred", "permissions"}`: the agent's preferred
//   values and the runner's permission states, for an implementation bound
//   under the agent;
// - `{"extension", "dispose"}`: handles a dropped reply carried (item 10);
// - `{"extension", "cancel"}`: a send let go before its reply (LLP
//   1133.016 D15 item 2);
// - `{"extension", "foreground"}`: the app went to the foreground or left
//   it (item 3);
// - `{"extension", "view", "displayed"|"bound", "origin"}`: a package view's
//   displayed state or binding prop changed (LLP 1133.008 D8 item 2);
// - `{"extension", "surface", "displayed", "origin"}`: the canvases of a
//   surface its input feeds were displayed or hidden (LLP 1133.013 D6);
// - `{"extension", "woke", "outcome"}`: a wake it raised ended (LLP
//   1133.017 D8), told to the `ended` its `context.wake` gave;
// - `{"extension", "sync", "args"}`, through `call`: data code's
//   synchronous form.
//
// A picture of a package's `img` scheme comes through the table's `image`
// entry instead (`ExactExtensions.image`), since its answer is an image.
//
// An implementation answers an error as `{"error": code}`. A long call no
// implementation takes (no package registered the extension, its image
// did not load, or the request has no form above) is refused
// `NotSupportedError` (`ExactReply.refuse`). At the session's end each
// adapter's `destroy` is called and waited for, a second at most (item 1).
// An interface that declares events (LLP 1133.004 D6) gives its init two
// more: `emit: @escaping (String, [Any], UInt64?) -> Void`, which raises one
// with the device's origin and its optional registration number, and
// `activation: @escaping (String, [Any], String?) ->
// [AnyHashable: Any]`, the `userInfo` entry for content whose opening
// raises one (or opens the location given) through the host's delegate.
//
import Foundation
import CoreFoundation
import CoreGraphics
import Security
#if canImport(ExactPackage)
import ExactPackage
#endif

/// Holds the admission callback until the package answers or lets it go.
private final class AdmissionReply {
    private let lock = NSLock()
    private var finish: (([String: Any]?) -> Void)?

    init(_ finish: @escaping ([String: Any]?) -> Void) { self.finish = finish }

    func send(_ answer: [String: Any]) { settle(answer) }

    private func settle(_ answer: [String: Any]?) {
        lock.lock()
        let callback = finish
        finish = nil
        lock.unlock()
        callback?(answer)
    }

    deinit { settle(nil) }
}

/// One extension's adapter, as the build writes it.
open class ExactExtensionAdapter {
    public init() {}
    open func later(_ name: String, _ args: [String: Any], preferred: Any?, origin: String, request: Int?, registration: UInt64?, reply: ExactReply) {
        reply.refuse("NotSupportedError")
    }
    private static let registrationsMax = 64
    private struct PendingAdmit {
        let isSource: Bool
        let name: String
        let args: [String: Any]
        let preferred: Any?
        let origin: String
        let request: Int?
        let generation: UInt64?
        let registration: UInt64?
        let field: String
        let denied: String
        let reply: ExactReply
    }
    private var registrations: Set<UInt64> = []
    private var nextAdmit: UInt64 = 1
    private var pendingAdmits: [UInt64: PendingAdmit] = [:]

    func read(_ name: String, _ args: [String: Any], isSource: Bool, request body: [String: Any], generation: UInt64?, registration: UInt64?, reply: ExactReply) {
        precondition(Thread.isMainThread)
        if let registration {
            guard registrations.contains(registration) || registrations.count < Self.registrationsMax else {
                return reply.send(["error": "QuotaExceededError", "message": "too many open registrations"])
            }
            registrations.insert(registration)
            assert(registrations.count <= Self.registrationsMax)
        }
        let admit = body["admit"] as? [String: Any]
        let origin = body["origin"] as? String
        let request = body["request"] as? Int
        guard let status = admit?["status"] as? String, let field = admit?["field"] as? String else {
            return later(name, args, preferred: body["preferred"], origin: origin ?? "app",
                         request: request, registration: registration, reply: reply)
        }
        let ticket = nextAdmit
        nextAdmit &+= 1
        pendingAdmits[ticket] = PendingAdmit(
            isSource: isSource, name: name, args: args, preferred: body["preferred"],
            origin: origin ?? "device", request: request,
            generation: generation, registration: registration,
            field: field, denied: admit?["denied"] as? String ?? "NotAllowedError",
            reply: reply
        )
        // Main-thread completions run inline so a following release or cancel
        // cannot overtake installation, matching main; off-main completions hop
        // onto main because package callbacks are main-thread only.
        let probe = AdmissionReply { [weak self] answer in
            if Thread.isMainThread {
                self?.finishAdmit(ticket, answer: answer)
            } else {
                DispatchQueue.main.async { [weak self] in
                    self?.finishAdmit(ticket, answer: answer)
                }
            }
        }
        ask(status, [:], answer: probe.send)
    }

    /// Non-prompting permission states accepted by preflight admission, including
    /// package-specific access values such as Contacts' `full` and Calendar's `write-only`.
    private static let admittedStatuses: Set<String> = [
        "granted", "denied", "limited", "full", "write-only", "restricted",
    ]

    private static func statusField(_ answer: [String: Any], path: String) -> String? {
        if !path.contains(".") { return answer[path] as? String }
        var cur: Any = answer
        for part in path.split(separator: ".") {
            guard let dict = cur as? [String: Any], let next = dict[String(part)] else { return nil }
            cur = next
        }
        return cur as? String
    }

    private func finishAdmit(_ ticket: UInt64, answer: [String: Any]?) {
        precondition(Thread.isMainThread)
        guard let entry = pendingAdmits.removeValue(forKey: ticket) else { return }
        guard let answer else { return entry.reply.fail("the module dropped the reply") }
        if let registration = entry.registration, !registrations.contains(registration) {
            return entry.reply.send(["error": "AbortError", "message": "registration closed"])
        }
        guard answer["error"] == nil,
              let state = Self.statusField(answer, path: entry.field),
              Self.admittedStatuses.contains(state) else {
            return entry.reply.send(["error": entry.denied, "message": "person-required"])
        }
        later(entry.name, entry.args, preferred: entry.preferred, origin: entry.origin,
              request: entry.request, registration: entry.registration, reply: entry.reply)
    }

    @discardableResult
    private func abortAdmits(where withdrawn: (PendingAdmit) -> Bool, message: String) -> Bool {
        precondition(Thread.isMainThread)
        let tickets = pendingAdmits.keys.filter { ticket in
            guard let entry = pendingAdmits[ticket] else { return false }
            return withdrawn(entry)
        }.sorted()
        guard !tickets.isEmpty else { return false }
        let removed = tickets.compactMap { pendingAdmits.removeValue(forKey: $0) }
        for entry in removed {
            entry.reply.send(["error": "AbortError", "message": message])
        }
        return true
    }

    func close(_ name: String, args: [String: Any]?, hasArgs: Bool, registration: UInt64?) {
        precondition(Thread.isMainThread)
        if let registration {
            registrations.remove(registration)
            abortAdmits(where: { $0.registration == registration }, message: "registration closed")
        } else if !hasArgs {
            abortAdmits(
                where: { $0.isSource && $0.registration == nil && $0.name.utf8.elementsEqual(name.utf8) },
                message: "source released"
            )
        }
        if let args { release(name, args: args, registration: registration) } else { release(name) }
    }

    func cancelRequest(_ request: Int, generation: UInt64?) {
        precondition(Thread.isMainThread)
        if abortAdmits(where: { $0.request == request && $0.generation == generation }, message: "request cancelled") {
            return
        }
        cancel(request)
    }

    func resetRegistrations(ending: Bool = false) {
        precondition(Thread.isMainThread)
        registrations.removeAll()
        abortAdmits(where: { ending || $0.registration != nil }, message: "package call ended before admission")
    }

    /// The implementation's own answer to `name`, read by the host itself
    /// (the permission's status, before a call not the app's).
    open func ask(_ name: String, _ args: [String: Any], answer: @escaping ([String: Any]) -> Void) {
        answer(["error": "NotSupportedError"])
    }
    open func call(_ name: String, _ args: [String: Any]) throws -> [String: Any] {
        ["error": "NotSupportedError"]
    }
    open func release(_ name: String) {}
    open func release(_ name: String, args: [String: Any], registration: UInt64?) {}
    open func preferred(_ values: [String: Any]) {}
    open func dispose(_ ids: [String]) {}
    open func cancel(_ request: Int) {}
    open func foreground(_ shown: Bool) {}
    open func destroy(_ done: @escaping () -> Void) { done() }
    open func view(_ tag: String, id: String, props: [String: String], events: ExactNativeEvents) throws -> ExactNativeInstance {
        throw ExactNativeRefusal("no view \(tag)")
    }
    open func displayed(_ id: String, _ shown: Bool, origin: String) {}
    open func bound(_ id: String, _ prop: String, origin: String) {}
    open func image(_ source: String, width: Int, height: Int, fit: String, owned: Bool, reply: @escaping (CGImage?, String?) -> Void) {
        reply(nil, "NotSupportedError")
    }
    open func permissions(_ states: [String: String]) {}
    open func displayed(surface: String, _ shown: Bool, origin: String) {}
    open func orientation(_ angle: Double) {}
    /// The host's wake for this extension's due requests (`ExactWake`'s fields as a dictionary).
    open func due(_ wake: [String: Any], done: @escaping (Bool) -> Void) { done(true) }
    /// The authenticator entry (ExactPackage.swift's `ExactAuthenticator`),
    /// for the extension `exactAuthenticator` names.
    open func evaluate(_ accessControl: SecAccessControl, _ request: [String: Any], reply: @escaping (AnyObject?, [String: Any]?) -> Void) {
        reply(nil, ["error": "NotSupportedError", "message": "this extension serves no authenticator"])
    }
}

/// The adapters of each session's module, by extension; main thread only.
enum ExactExtensions {
    private static var made: [ObjectIdentifier: [String: ExactExtensionAdapter]] = [:]
    private struct Facts {
        var preferred: [String: Any]?
        var permissions: [String: String]?
        var foreground: Bool?
    }
    private static var facts: [ObjectIdentifier: [String: Facts]] = [:]
    private static var angles: [ObjectIdentifier: Double] = [:]

    static var loadSeconds: Double {
        #if canImport(ExactPackage)
        return ExactPackageLibrary.loadSeconds
        #else
        return 0
        #endif
    }

    private static func disclose(_ m: ExactModule, _ name: String) {
        #if canImport(ExactPackage)
        guard m.context.agent, let module = exactPackageModules[name],
              let json = exactJSON(["extension": name, "state": ["loaded": ExactPackageLibrary.loaded(module)]]) else { return }
        m.context.changed("exact-state:" + String(decoding: json, as: UTF8.self))
        #endif
    }

    /// Each session's id, as its adapters' contexts say it.
    private static var sessions: [ObjectIdentifier: String] = [:]
    private static var nextSession = 0
    /// The `ended` each `context.wake` gave, by module, extension and id.
    static var ended: [String: (String) -> Void] = [:]
    /// The live modules, in the order they were made: the first is handed
    /// a due wake (LLP 1133.017 D7: the app's first session).
    private static var modules: [WeakModule] = []
    /// The process's one observer of the host's due wakes, made with the
    /// first module and kept after the last one ends, so a module made then
    /// adds no second observer and a wake is handed over once.
    private static var dueWakes: NSObjectProtocol?

    /// A module was made. The first live one hears the host's due wakes
    /// (`exact.wakes.due`, ExactKit's Wakes.swift), each handed to its
    /// extension's adapter; then the host is told a module is ready, so it
    /// hands over a wake it holds.
    static func created(_ m: ExactModule) {
        modules.append(WeakModule(m))
        for name in names { disclose(m, name) }
        if dueWakes == nil {
            dueWakes = NotificationCenter.default.addObserver(forName: Notification.Name("exact.wakes.due"), object: nil, queue: .main) { note in
                guard let offer = note.object as? NSMutableDictionary, let due = offer as? [String: Any],
                      let name = due["package"] as? String, let token = due["token"] as? String,
                      let m = modules.lazy.compactMap({ $0.module }).first, let a = adapter(m, name) else { return }
                offer["taken"] = true
                a.due(due) { success in
                    let body: [String: Any] = ["token": token, "package": name, "success": success]
                    NotificationCenter.default.post(name: Notification.Name("exact.wakes.done"), object: body as NSDictionary)
                }
            }
        }
        DispatchQueue.main.async { NotificationCenter.default.post(name: Notification.Name("exact.wakes.ready"), object: nil) }
        // An interface declared `"start": "load"` (LLP 1133.015 D16 item 1): its implementation is made now, once the
        // host has made the module after first pixel, rather than at its first call.
        if !exactStartAtLoad.isEmpty {
            DispatchQueue.main.async { [weak m] in
                guard let m else { return }
                for name in exactStartAtLoad { _ = adapter(m, name) }
            }
        }
    }

    /// The extensions this artifact composes, for the host to bind.
    static var names: [String] { exactExtensions.keys.sorted() }

    /// The extensions a drive binds as in production (`--bind`, `EXACT_AGENT_BIND`).
    static let real = Set((ProcessInfo.processInfo.environment["EXACT_AGENT_BIND"] ?? "").split(separator: ",").map(String.init))

    /// Each session's track table, which its adapters share (LLP 1133.009 D10 item 6).
    private static var tables: [ObjectIdentifier: AnyObject] = [:]

    private static func adapter(_ m: ExactModule, _ name: String) -> ExactExtensionAdapter? {
        let key = ObjectIdentifier(m)
        if let a = made[key]?[name] { return a }
        guard let make = exactExtensions[name] else { return nil }
        let session = sessions[key] ?? {
            nextSession += 1
            sessions[key] = String(nextSession)
            return String(nextSession)
        }()
        let a = make(m, session)
        made[key, default: [:]][name] = a
        if let held = facts[key]?[name] {
            if let states = held.permissions { a.permissions(states) }
            if let values = held.preferred { a.preferred(values) }
            if let shown = held.foreground { a.foreground(shown) }
        }
        if let angle = angles[key] { a.orientation(angle) }
        for module in modules.compactMap({ $0.module }) { disclose(module, name) }
        return a
    }

    /// An `app:/` path in the session's directories, including a destination
    /// the package will create, reached through no symbolic link.
    static func file(_ path: String, _ module: ExactModuleContext) -> URL? {
        guard path.hasPrefix("app:/") else { return nil }
        let parts = path.dropFirst(5).split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        let roots = ["data": module.data, "cache": module.cache, "tmp": module.temporary]
        guard let root = roots[parts[0]] else { return nil }
        return AppFileWalk.destination(root, Array(parts.dropFirst()))
    }

    /// An `app:/` directory in the session's roots, including one the package
    /// will create, reached through no symbolic link.
    static func directory(_ path: String, _ module: ExactModuleContext) -> URL? {
        guard path.hasPrefix("app:/") else { return nil }
        let parts = path.dropFirst(5).split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        let roots = ["data": module.data, "cache": module.cache, "tmp": module.temporary]
        guard let root = roots[parts[0]] else { return nil }
        return AppFileWalk.directory(root, Array(parts.dropFirst()))
    }

    /// Empty and recreate an admitted `app:/` directory through checked
    /// descriptors, retaining the new directory for the package's writes.
    static func replaceDirectory(_ path: String, _ module: ExactModuleContext) -> FileHandle? {
        guard path.hasPrefix("app:/") else { return nil }
        let parts = path.dropFirst(5).split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        let roots = ["data": module.data, "cache": module.cache, "tmp": module.temporary]
        guard let name = parts.first, let root = roots[name] else { return nil }
        return AppFileWalk.replaceDirectory(root, Array(parts.dropFirst()))
    }

    static func resetRegistrations(_ m: ExactModule) {
        for adapter in (made[ObjectIdentifier(m)] ?? [:]).values { adapter.resetRegistrations() }
    }

    static func replace(_ m: ExactModule?, body: UnsafePointer<UInt8>?, length: Int, ctx: UnsafeMutableRawPointer?) {
        precondition(body == nil && length == 0 && ctx == nil)
        if let m { resetRegistrations(m) }
    }

    static func moduleLater(_ m: ExactModule?, body: UnsafePointer<UInt8>?, length: Int, generation: UInt64?, ctx: UnsafeMutableRawPointer?, fn: ExactModuleReplyFn?) {
        guard let fn else { return replace(m, body: body, length: length, ctx: ctx) }
        let reply = ExactReply(ctx: ctx, fn: fn)
        guard let m else { return reply.fail("no module instance") }
        let data = body.map { Data(bytes: $0, count: length) } ?? Data()
        guard let request = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return reply.fail("the request was not a JSON object")
        }
        if !later(m, request, generation: generation, reply: reply) { m.later(request, reply: reply) }
    }

    /// A runner request. Returns `false` for app-owned calls.
    static func later(_ m: ExactModule, _ request: [String: Any], generation: UInt64? = nil, reply: ExactReply) -> Bool {
        guard let extensionName = request["extension"] as? String else { return false }
        guard exactExtensions[extensionName] != nil else {
            reply.refuse("NotSupportedError")
            return true
        }
        let args = request["args"] as? [String: Any]
        var registration: UInt64?
        if let raw = request["registration"] {
            guard let number = raw as? NSNumber,
                  CFGetTypeID(number) != CFBooleanGetTypeID(),
                  !CFNumberIsFloatType(number),
                  let id = raw as? UInt64, id > 0, id < (1 << 53) else {
                reply.refuse("TypeError", "registration must be an integer from 1 through 2^53 - 1")
                return true
            }
            let validReadArgs = request["args"] == nil || args != nil
            let read = (request["source"] as? String)?.isEmpty == false && request["release"] == nil && validReadArgs
            let close = (request["release"] as? String)?.isEmpty == false && request["source"] == nil && args != nil && request["preferred"] == nil
            let conflicting = request["send"] != nil || request["view"] != nil || request["surface"] != nil
                || request["dispose"] != nil || request["cancel"] != nil || request["woke"] != nil
                || request["foreground"] != nil || request["permissions"] != nil
            guard !conflicting, read || close else {
                reply.refuse("TypeError", "registration requires a named source or grouped release")
                return true
            }
            registration = id
        }
        let key = ObjectIdentifier(m)
        let existing = made[key]?[extensionName]
        // Facts do not constitute use; teardown has nothing to act on before use.
        if request["source"] == nil, request["send"] == nil {
            var held = facts[key]?[extensionName] ?? Facts()
            var told = false
            if let states = request["permissions"] as? [String: String] {
                held.permissions = states
                existing?.permissions(states)
                told = true
            }
            if let values = request["preferred"] as? [String: Any] {
                held.preferred = values
                existing?.preferred(values)
                told = true
            }
            if let shown = request["foreground"] as? Bool {
                held.foreground = shown
                existing?.foreground(shown)
                told = true
            }
            if told {
                facts[key, default: [:]][extensionName] = held
                reply.send([:])
                return true
            }
            if existing == nil, request["release"] != nil || request["dispose"] != nil || request["cancel"] != nil || request["woke"] != nil {
                reply.send([:])
                return true
            }
        }
        guard let a = adapter(m, extensionName) else {
            reply.refuse("NotSupportedError")
            return true
        }
        if let name = request["send"] as? String {
            for option in (args ?? [:]).keys where !(args?[option] is NSNull) {
                if let member = exactCredentialMembers["\(extensionName)#\(name).\(option)"] {
                    _ = adapter(m, member)
                }
            }
        }
        if let view = request["view"] as? String {
            let origin = request["origin"] as? String ?? "app"
            if let shown = request["displayed"] as? Bool { a.displayed(view, shown, origin: origin) }
            if let prop = request["bound"] as? String, !(request["value"] is NSNull) { a.bound(view, prop, origin: origin) }
            reply.send([:])
        } else if let surface = request["surface"] as? String, let shown = request["displayed"] as? Bool {
            a.displayed(surface: surface, shown, origin: request["origin"] as? String ?? "app")
            reply.send([:])
        } else if let name = request["release"] as? String {
            a.close(name, args: args, hasArgs: request["args"] != nil, registration: registration)
            reply.send([:])
        } else if let ids = request["dispose"] as? [String] {
            a.dispose(ids)
            reply.send([:])
        } else if let cancelled = request["cancel"] as? Int {
            a.cancelRequest(cancelled, generation: generation)
            reply.send([:])
        } else if let id = request["woke"] as? String {
            ended.removeValue(forKey: "\(ObjectIdentifier(m).hashValue) \(extensionName) \(id)")?(request["outcome"] as? String ?? "completed")
            reply.send([:])
        } else if let name = (request["source"] ?? request["send"]) as? String {
            a.read(name, args ?? [:], isSource: request["source"] is String, request: request, generation: generation, registration: registration, reply: reply)
        } else {
            reply.refuse("NotSupportedError")
        }
        return true
    }

    /// Package view `tag` of node `id`, made by `extension`'s adapter in `m`'s
    /// session, which is made now if no call made it first.
    static func view(_ m: ExactModule, _ extensionName: String, _ tag: String, id: String, props: [String: String], events: ExactNativeEvents) throws -> ExactNativeInstance {
        guard let a = adapter(m, extensionName) else { throw ExactNativeRefusal("no extension \(extensionName) for \(tag)") }
        return try a.view(tag, id: id, props: props, events: events)
    }

    /// The session window's angle changed: each adapter made in `m`'s session is told.
    static func orientation(_ m: ExactModule, _ angle: Double) {
        angles[ObjectIdentifier(m)] = angle
        for a in (made[ObjectIdentifier(m)] ?? [:]).values { a.orientation(angle) }
    }

    /// A synchronous form (`{"extension", "sync", "args"}`); `nil` for a request that names no extension.
    static func call(_ m: ExactModule, _ request: [String: Any]) throws -> [String: Any]? {
        guard let extensionName = request["extension"] as? String else { return nil }
        guard let a = adapter(m, extensionName), let name = request["sync"] as? String else {
            return ["error": "NotSupportedError"]
        }
        return try a.call(name, request["args"] as? [String: Any] ?? [:])
    }

    /// A picture of `extension`'s `img` scheme (LLP 1133.019 D11 item 1),
    /// which the runner admitted: its adapter, made now if no call made it
    /// first, draws it.
    static func image(_ m: ExactModule, _ request: [String: Any], reply: @escaping (CGImage?, String?) -> Void) {
        guard let name = request["extension"] as? String, let a = adapter(m, name),
              let source = request["source"] as? String else { return reply(nil, "NotSupportedError") }
        a.image(source, width: request["width"] as? Int ?? 0, height: request["height"] as? Int ?? 0,
                fit: request["fit"] as? String ?? "fill", owned: request["owned"] as? Bool ?? false, reply: reply)
    }

    /// A presence check (LLP 1133.010 D13), by the extension whose
    /// interface declares the authenticator entry, made now if no call
    /// made it first.
    static func authenticate(_ m: ExactModule, _ request: [String: Any], _ accessControl: SecAccessControl,
                             reply: @escaping (AnyObject?, [String: Any]?) -> Void) {
        guard let name = exactAuthenticator, let a = adapter(m, name) else {
            return reply(nil, ["error": "NotSupportedError", "message": "this build composes no authenticator"])
        }
        a.evaluate(accessControl, request, reply: reply)
    }

    /// The session's module is going: each adapter finishes what it must,
    /// waited for a second at most on the main run loop, and goes with it.
    static func destroy(_ m: ExactModule) {
        let key = ObjectIdentifier(m)
        modules.removeAll { $0.module == nil || $0.module === m }
        let adapters = made.removeValue(forKey: key) ?? [:]
        for a in adapters.values { a.resetRegistrations(ending: true) }
        #if canImport(ExactPackage)
        if let session = sessions[key] { ExactCredentialMembers.cancelSession(session) }
        #endif
        sessions[key] = nil
        #if canImport(ExactPackage)
        (tables[key] as? ExactTracks)?.endViewBindings()
        #endif
        tables[key] = nil
        facts[key] = nil
        angles[key] = nil
        guard !adapters.isEmpty else { return }
        var waiting = Set(adapters.keys)
        for (name, a) in adapters {
            a.destroy { waiting.remove(name) }
        }
        let deadline = Date().addingTimeInterval(1)
        while !waiting.isEmpty, Thread.isMainThread, Date() < deadline {
            _ = RunLoop.main.run(mode: .default, before: deadline)
        }
        if !waiting.isEmpty {
            m.context.diagnostics.log("extensions \(waiting.sorted().joined(separator: ", ")): not finished a second after the session's end; let go as they stand")
        }
    }
}

/// A capture's claims on the host's audio session (LLP 1133.009 D7), through
/// the host table's `audio_claim` and `audio_release` (NativeHatches.swift).
enum AudioClaims {
    typealias EventFn = @convention(c) (UnsafeMutableRawPointer?, UInt32) -> Void
    /// `audio_claim(host, mode, modeLen, options, background, event, ctx)` → claim (0: refused).
    typealias ClaimFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, UInt64, UInt32, EventFn, UnsafeMutableRawPointer?) -> UInt64
    typealias ReleaseFn = @convention(c) (UnsafeMutableRawPointer?, UInt64) -> Void
    final class Box {
        let events: (String) -> Void
        init(_ events: @escaping (String) -> Void) { self.events = events }
    }
    /// Whether a capture's claim changes the session after it returns (AudioSession.swift).
    #if os(iOS) || os(tvOS)
    static let defersActivation = true
    #else
    static let defersActivation = false
    #endif
    /// `AVAudioSession.CategoryOptions` by name, as the host's bits read them.
    static let options = ["mixWithOthers", "duckOthers", "allowBluetoothHFP", "allowBluetoothA2DP", "defaultToSpeaker",
                          "bluetoothHighQualityRecording", "farFieldInput", "overrideMutedMicrophoneInterruption"]

    /// The release, or nil when the host refused the claim; a host with no
    /// audio session owner composes nothing, and the claim is empty.
    static func claim(_ h: ExactHatches, mode: String?, options: [String], background: Bool, events: @escaping (String) -> Void) -> (() -> Void)? {
        guard let claimFn = h.audioClaimFn, let releaseFn = h.audioReleaseFn else {
            if defersActivation { DispatchQueue.main.async { events("active") } }
            return {}
        }
        let bits = options.reduce(UInt64(0)) { bits, name in Self.options.firstIndex(of: name).map { bits | 1 << UInt64($0) } ?? bits }
        let box = Unmanaged.passRetained(Box(events)), word = Array((mode ?? "").utf8)
        let id = word.withUnsafeBufferPointer { claimFn(h.host, $0.baseAddress, UInt32($0.count), bits, background ? 1 : 0, audioEvent, box.toOpaque()) }
        guard id != 0 else { box.release(); return nil }
        let host = h.host
        return { releaseFn(host, id); box.release() }
    }
}

/// A package's call of the app's handler (LLP 1133.016 D15 item 1), through
/// the host table's `invoke` (NativeHatches.swift): the runner admits and
/// runs it and answers JSON, given to `reply` on the main thread after the
/// call that asked has returned.
enum Invocations {
    /// `invoke(host, body, len, reply, ctx)`: `reply(ctx, answer, len)` once.
    typealias ReplyFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32) -> Void
    typealias InvokeFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, ReplyFn, UnsafeMutableRawPointer?) -> Void
    final class Box {
        let reply: ([String: Any]) -> Void
        init(_ reply: @escaping ([String: Any]) -> Void) { self.reply = reply }
    }

    static func invoke(_ h: ExactHatches?, _ body: [String: Any], reply: @escaping ([String: Any]) -> Void) {
        guard let h, let fn = h.invokeFn else {
            return reply(["error": "NotSupportedError", "message": "this host runs no handler for a package"])
        }
        guard let data = exactJSON(body) else { return reply(["error": "TypeError", "message": "the handler's arguments are not JSON"]) }
        let box = Unmanaged.passRetained(Box(reply)), bytes = [UInt8](data)
        bytes.withUnsafeBufferPointer { fn(h.host, $0.baseAddress, UInt32($0.count), invokeReply, box.toOpaque()) }
    }
}

private let invokeReply: Invocations.ReplyFn = { ctx, bytes, length in
    guard let ctx else { return }
    let box = Unmanaged<Invocations.Box>.fromOpaque(ctx).takeRetainedValue()
    let data = bytes.map { Data(bytes: $0, count: Int(length)) } ?? Data()
    let answer = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? ["error": "OperationError", "message": "the runner's answer was not JSON"]
    // After the call that asked has returned, as a handler's answer always is on the web.
    DispatchQueue.main.async { box.reply(answer) }
}

/// The host's word for an audio session event, to the claim's `events`.
private let audioEvent: AudioClaims.EventFn = { ctx, code in
    guard let ctx else { return }
    let box = Unmanaged<AudioClaims.Box>.fromOpaque(ctx).takeUnretainedValue()
    box.events(["", "interrupted", "resumed", "reset", "route", "active", "refused"][Int(min(code, 6))])
}

#if canImport(ExactPackage)
// Only an artifact that composes packages has their seam to compile against.
extension ExactExtensions {
    static func tracks(_ m: ExactModule) -> ExactTracks {
        let key = ObjectIdentifier(m)
        if let tracks = tables[key] as? ExactTracks { return tracks }
        let tracks = ExactTracks()
        tables[key] = tracks
        return tracks
    }

    static func prepareContext(_ m: ExactModule, _ name: String, _ context: ExactPackageContext) {
        if let shown = facts[ObjectIdentifier(m)]?[name]?.foreground { context.foreground = shown }
    }

    /// The context of extension `name`'s implementation in `m`'s session
    /// (ExactPackage.swift): the session's clock, journal, track table,
    /// files, the host's audio session, its canvases' inputs, the window's angle and
    /// the package's configuration.
    static func context(_ m: ExactModule, _ name: String, session: String) -> ExactPackageContext {
        let module = m.context, tracks = tracks(m)
        let label = module.poster["session"].flatMap { $0.isEmpty ? nil : $0 }
        return ExactPackageContext(
            agent: module.agent && !real.contains(name), session: session, hostSession: module.poster["owner"] ?? "",
            label: label,
            data: module.data, cache: module.cache, temporary: module.temporary,
            changed: { [weak module] topic in module?.changed(topic) },
            log: { [weak module] line in module?.diagnostics.log(line) },
            now: { [weak module] in module?.now() ?? 0 },
            tracks: tracks,
            file: { [weak module] path in module.flatMap { file(path, $0) } },
            directory: { [weak module] path in module.flatMap { directory(path, $0) } },
            replaceDirectory: { [weak module] path in module.flatMap { replaceDirectory(path, $0) } },
            asset: { [weak module] path in module?.resolveAsset(path, strict: true) },
            audioSession: ExactAudioSession(defersActivation: AudioClaims.defersActivation) { [weak m] mode, options, background, events in
                m?.hatches.flatMap { AudioClaims.claim($0, mode: mode, options: options, background: background, events: events) }
            },
            picture: { [weak m] kind, source in m?.hatches?.picture(kind, source) },
            surfaces: ExactSurfaces { [weak m] surface in
                guard m?.hatches?.hasSurface(surface) == true else { return nil }
                return ExactSurfaceInput(surface: surface) { [weak m] sensor, values, dropped, at, ended in
                    m?.hatches?.sensor(surface, sensor, values, dropped: dropped, at: at, ended: ended)
                }
            },
            orientation: { [weak m] in m?.hatches?.window?.angle ?? 0 },
            view: { [weak module] in module?.sessionView as? ExactPackagePlatformView },
            invoke: { [weak m] handle, handler, args, reply in
                let body: [String: Any] = ["extension": name, "handle": handle, "handler": handler, "args": args]
                Invocations.invoke(m?.hatches, body, reply: reply)
            },
            emit: { [weak module] event, args, registration in module?.emit(name, event, args, registration: registration) },
            activation: { [weak module] event, args, navigate in
                module?.activation(name, event, args, navigate: navigate) ?? [:]
            },
            wake: { [weak module] event, args, id, done in
                ended["\(ObjectIdentifier(m).hashValue) \(name) \(id)"] = done
                module?.wake(name, event, args, id: id)
            },
            wakes: ExactWakes { [weak module] key, request in
                var request = request
                // The host's store keeps the wall clock; the session's may be the agent's.
                if let at = request?["at"] as? Double, let now = module?.now() { request?["at"] = at - now + Date().timeIntervalSince1970 * 1000 }
                let body: [String: Any] = ["package": name, "key": key, "request": request ?? NSNull()]
                NotificationCenter.default.post(name: Notification.Name("exact.wakes.request"), object: body as NSDictionary)
            },
            transfers: ExactTransfers { [roots = ["data": module.data, "cache": module.cache, "tmp": module.temporary]] op, args in
                let box = NSMutableDictionary(dictionary: args)
                box["op"] = op
                box["roots"] = roots
                box["package"] = name
                NotificationCenter.default.post(name: Notification.Name("exact.transfers"), object: box)
                return box["reply"]
            },
            pads: ExactPads(driven: module.agent, injected: injectedPads),
            after: { [weak module] ms, coalescing, body in
                // A host without the session clock's timer: the wall's.
                guard let module, module.afterFn != nil else {
                    let work = DispatchWorkItem(block: body)
                    DispatchQueue.main.asyncAfter(deadline: .now() + ms / 1000, execute: work)
                    return work.cancel
                }
                return module.after(ms, coalescing: coalescing, body).stop
            },
            regions: ExactRegions { op, args in
                let box = NSMutableDictionary(dictionary: args)
                box["op"] = op
                box["package"] = name
                NotificationCenter.default.post(name: Notification.Name("exact.regions"), object: box)
                return box["reply"]
            },
            push: ExactPushRegistration {
                let box = NSMutableDictionary(dictionary: ["op": "read"])
                NotificationCenter.default.post(name: Notification.Name("exact.push"), object: box)
                return box["reply"] as? [String: Any]
            },
            calls: ExactCallsCarrier { op, args in
                let box = NSMutableDictionary(dictionary: args)
                box["op"] = op
                NotificationCenter.default.post(name: Notification.Name("exact.calls"), object: box)
                return box["reply"]
            },
            hostEvents: ExactHostEvents { event in
                let box = NSMutableDictionary(dictionary: ["event": event, "session": label ?? session])
                NotificationCenter.default.post(name: Notification.Name("exact.hostEvents"), object: box)
                return (box["reply"] as? [String: Any])?["items"] as? [NSObject] ?? []
            },
            expireWake: { [weak module] id in module?.expireWake(name, id: id) },
            state: { [weak module] fields in
                guard let module, module.agent else { return }
                let body: [String: Any] = ["extension": name, "state": fields]
                guard let json = exactJSON(body) else {
                    return module.diagnostics.log("\(name): its state is not JSON")
                }
                module.changed("exact-state:" + String(decoding: json, as: UTF8.self))
            },
            config: exactPackageConfig[name].flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] } ?? [:])
    }

    /// `EXACT_AGENT_PADS`: a drive's test pads (ExactPads), a JSON list.
    private static let injectedPads: [[String: Any]] = {
        guard let text = ProcessInfo.processInfo.environment["EXACT_AGENT_PADS"] else { return [] }
        return (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [[String: Any]] ?? []
    }()
}
#endif
extension ExactModuleContext {
    /// Raise `extensionName`'s event `name` with `args` (LLP 1133.004 D6):
    /// delivered in order, once, with the device's origin. Its one channel
    /// to the runner is `changed`; the sequence number keeps two alike from
    /// coalescing as two announcements of one topic do. Any thread: the
    /// count is the main thread's, so a call from elsewhere hops there.
    public func emit(_ extensionName: String, _ name: String, _ args: [Any], registration: UInt64? = nil) {
        guard Thread.isMainThread else {
            let boxed = ExactEmitted(args)
            return DispatchQueue.main.async { [weak self] in self?.emit(extensionName, name, boxed.args, registration: registration) }
        }
        emitted &+= 1
        var body: [String: Any] = ["extension": extensionName, "event": name, "args": args, "seq": emitted]
        if let registration {
            precondition(registration > 0 && registration < (1 << 53))
            body["registration"] = registration
        }
        guard let json = exactJSON(body) else {
            diagnostics.log("\(extensionName).\(name): its arguments are not JSON")
            return
        }
        changed("exact-event:" + String(decoding: json, as: UTF8.self))
    }

    /// Raise `extensionName`'s wake event `name` for the platform object
    /// `id` (LLP 1133.017 D8), through `changed` as an emitted event goes;
    /// the runner tells the extension `{"woke": id, "outcome"}` at its end.
    public func wake(_ extensionName: String, _ name: String, _ args: [Any], id: String) {
        let body: [String: Any] = ["extension": extensionName, "event": name, "args": args, "id": id]
        guard let json = exactJSON(body) else {
            diagnostics.log("\(extensionName).\(name): its arguments are not JSON")
            return
        }
        changed("exact-wake:" + String(decoding: json, as: UTF8.self))
    }

    /// The platform expired `extensionName`'s wake `id` (`context.expireWake`).
    public func expireWake(_ extensionName: String, id: String) {
        let body = ["extension": extensionName, "id": id]
        guard let json = try? JSONSerialization.data(withJSONObject: body) else { return }
        changed("exact-wake-expired:" + String(decoding: json, as: UTF8.self))
    }

    /// The `userInfo` entry for content the module posts whose activation
    /// raises `name` (LLP 1133.004 D6, D7): the host's notification delegate
    /// reads it when the person opens the notification, opens `navigate` if
    /// given, else raises the event on the session that posted it. Empty
    /// for `args` that are not JSON.
    public func activation(_ extensionName: String, _ name: String, _ args: [Any], navigate: String? = nil) -> [AnyHashable: Any] {
        guard let json = exactJSON(args) else {
            diagnostics.log("\(extensionName).\(name): its arguments are not JSON")
            return [:]
        }
        var entry: [String: Any] = poster
        entry["extension"] = extensionName; entry["event"] = name; entry["args"] = String(decoding: json, as: UTF8.self)
        if let navigate { entry["navigate"] = navigate }
        return ["exact": entry]
    }
}

private final class WeakModule {
    weak var module: ExactModule?
    init(_ module: ExactModule) { self.module = module }
}

/// An emitted event's arguments on their way to the main thread.
private final class ExactEmitted: @unchecked Sendable {
    let args: [Any]
    init(_ args: [Any]) { self.args = args }
}
