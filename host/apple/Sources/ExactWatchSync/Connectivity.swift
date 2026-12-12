// The only WCSession owner. Delegate and lifecycle callbacks become events on one queue;
// `WatchReceive` (the watch) and `WatchSend` (the phone) decide what follows.
#if os(iOS) || os(watchOS)
import CryptoKit
import ExactCore
import Foundation
import WatchConnectivity
import os
#if os(iOS)
import UIKit
#else
import WidgetKit
#endif

public final class ExactWatchSync: NSObject, WCSessionDelegate, @unchecked Sendable {
    private static let shared = ExactWatchSync()
    private let queue = DispatchQueue(label: "dev.exact.watch-sync")
    private let log = Logger(subsystem: "dev.exact.watch", category: "sync")
    private var store: WatchStore?
    private var session: WCSession?

    /// Nil while WCSession has yet to answer through its delegate.
    private func activate() -> Bool? {
        guard WCSession.isSupported() else { return false }
        let session = WCSession.default
        self.session = session
        session.delegate = self
        if session.activationState == .activated { return true }
        session.activate()
        return nil
    }
    private func loadStore(watch: Bool) throws -> WatchStore {
        if let store { return store }
        let loaded = try WatchStore(bundle: .main, watch: watch)
        store = loaded
        return loaded
    }
    private func after(_ seconds: Int, _ work: @escaping () -> Void) {
        queue.asyncAfter(deadline: .now() + .seconds(seconds), execute: work)
    }

    #if os(watchOS)
    private var ready: ((Result<Void, Error>) -> Void)?
    private var refresh: (() -> Void)?
    private lazy var receiver: WatchReceiver = .init(ports: .init(
        activate: { [unowned self] in self.activate().map { $0 ? .activated : .activationFailed } },
        retained: { [unowned self] in self.session?.receivedApplicationContext["snapshot"] as? Data },
        store: { [unowned self] in try self.loadStore(watch: true) },
        readKeys: { [unowned self] envelope in
            try WatchKey.readCandidates(defaults: .standard, keys: self.keychain(), envelope: envelope)
        },
        stage: { try WatchFiles.local().writeStaged($0) },
        retire: { [unowned self] key in
            guard let keys = try? self.keychain() else { return .failed }
            return key.retire(in: keys, defaults: .standard)
        },
        provision: { [unowned self] reconcilePending, retained in
            try WatchKey.load(defaults: .standard, keys: self.keychain(), reconcilePending: reconcilePending, retained: retained)
        },
        open: { [unowned self] result in
            let boot = self.ready
            if case .success = result { self.ready = nil }
            boot?(result)
        },
        refresh: { [unowned self] in if let refresh = self.refresh { DispatchQueue.main.async(execute: refresh) } },
        reloadComplications: {
            let entries = Bundle.main.object(forInfoDictionaryKey: "ExactWatchEntries") as? [[String: Any]] ?? []
            for entry in entries {
                if let kind = entry["kind"] as? String { WidgetCenter.shared.reloadTimelines(ofKind: kind) }
            }
        },
        publish: { [unowned self] context in
            guard let session = self.session, session.activationState == .activated else { return .retryable }
            if WatchReceive.contextsMatch(session.applicationContext, context) { return .published }
            do {
                try session.updateApplicationContext(context)
                return .published
            } catch {
                let nsError = error as NSError
                self.log.notice("the watch's key was not published (\(nsError.domain, privacy: .public) code \(nsError.code))")
                return WatchReceive.classifyPublishError(domain: nsError.domain, code: nsError.code)
            }
        },
        schedule: { [unowned self] in self.after($0, $1) }))

    private func keychain() throws -> WatchKeychain {
        .local(service: try loadStore(watch: true).app)
    }

    /// Ask for readers of the last applied store, without waiting for activation.
    /// `ready` succeeds once; each failure before that says the store is not readable yet.
    public static func prepareWatch(ready: @escaping (Result<Void, Error>) -> Void) {
        shared.queue.async { shared.ready = ready; shared.receiver.feed(.launch) }
    }
    public static func scene(active: Bool) {
        shared.queue.async { shared.receiver.feed(.scene(active: active)) }
    }
    /// `refresh` runs on the main queue after each import the live session has not read.
    public static func subscribe(refresh: @escaping () -> Void) {
        shared.queue.async { shared.refresh = refresh; shared.receiver.feed(.subscribed) }
    }
    #else
    private var foreground: NSObjectProtocol?
    private var report: ((String) -> Void)?
    private var reportedFloor = false
    private let name = UUID().uuidString
    private lazy var sender: WatchSender = .init(ports: .init(
        observeForeground: { [unowned self] in
            self.foreground = NotificationCenter.default.addObserver(forName: UIApplication.didBecomeActiveNotification, object: nil, queue: nil) { [unowned self] _ in
                self.queue.async { self.sender.feed(.foreground) }
            }
        },
        activate: { [unowned self] in
            self.activate().map { active in
                if active, let session = self.session { self.observe(session.receivedApplicationContext) }
                return active ? .activated : .activationFailed
            }
        },
        enqueue: { [unowned self] in self.queue.async(execute: $0) },
        submit: { [unowned self] in self.submit() },
        report: { [unowned self] refusal in
            guard refusal == .oversized else { return }
            let line = "watch.sync: the selected values exceed the \(WatchEnvelope.limit) bytes WatchConnectivity carries; the watch keeps its last copy until they fit"
            self.log.error("\(line, privacy: .public)")
            if let report = self.report { DispatchQueue.main.async { report(line) } }
        },
        schedule: { [unowned self] in self.after($0, $1) }))

    /// The phone's hook for first pixel and durable store changes. `report` receives, on
    /// the main queue, a line for the developer when a selection can never be sent.
    public static func phone(report: @escaping (String) -> Void) -> () -> Void {
        shared.queue.async { shared.report = report }
        return { shared.queue.async { shared.sender.feed(.changed) } }
    }

    private func submit() -> WatchSend.Submitted {
        guard let session, session.activationState == .activated, session.isPaired, session.isWatchAppInstalled else { return .refused(.noWatch) }
        guard let peer = WatchPeer(session.receivedApplicationContext) else { return .refused(.noWatch) }
        guard let store = try? loadStore(watch: false) else { return .failed }
        return store.submit(sender: name, peer: peer, reportFloor: {
            if !reportedFloor {
                reportedFloor = true
                log.notice("an upgraded watch installation offers no usable format-2 key")
            }
        }) { try session.updateApplicationContext($0) }
    }
    private func observe(_ context: [String: Any]) {
        guard let peer = WatchPeer(context), peer.key2 != nil else { return }
        do { try loadStore(watch: false).observe(peer) }
        catch { log.error("the watch sync store could not load to record a format-2 offer") }
    }
    #endif

    public func session(_ session: WCSession, activationDidCompleteWith state: WCSessionActivationState, error: Error?) {
        queue.async {
            guard session === self.session else { return }
            let active = state == .activated && error == nil
            #if os(watchOS)
            self.receiver.feed(active ? .activated : .activationFailed)
            #else
            if active { self.observe(session.receivedApplicationContext) }
            self.sender.feed(active ? .activated : .activationFailed)
            #endif
        }
    }
    public func session(_ session: WCSession, didReceiveApplicationContext context: [String: Any]) {
        queue.async {
            guard session === self.session else { return }
            #if os(watchOS)
            if session.activationState == .activated { self.receiver.feed(.context) }
            #else
            self.observe(context)
            if session.activationState == .activated { self.sender.feed(.peer) }
            #endif
        }
    }
    #if os(iOS)
    public func sessionDidBecomeInactive(_ session: WCSession) {}
    public func sessionDidDeactivate(_ session: WCSession) {
        queue.async { self.sender.feed(.deactivated) }
    }
    public func sessionWatchStateDidChange(_ session: WCSession) { queue.async { self.sender.feed(.peer) } }
    #endif
}
#endif
