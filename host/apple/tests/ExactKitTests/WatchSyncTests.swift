import XCTest
#if os(macOS)
import AppKit
#endif
import CryptoKit
import Foundation
import ExactCore
import ExactSnapshot
@testable import ExactWatchSync
@testable import ExactKit

private extension WatchEnvelope {
    func open(recipient: String, key: Curve25519.KeyAgreement.PrivateKey? = nil, seed: Data? = nil) throws -> [String: Any] {
        try snapshot(decrypt(recipient: recipient, key: key, seed: seed))
    }
}

private extension WatchSend.Submitted {
    var result: String {
        switch self {
        case .accepted: "accepted"
        case .refused(.noWatch): "noWatch"
        case .refused(.oversized): "oversized"
        case .failed: "failed"
        }
    }
}

final class WatchSyncTests: XCTestCase {
    func testFormat1IsFrozen() throws {
        let key = try Curve25519.KeyAgreement.PrivateKey(rawRepresentation: Data(repeating: 7, count: 32))
        let retained = #"{"ciphertext":"kpjumGNtuLzqWQpsQN6j25Dk8RyBpS1aC5ER/TsUWxqaLP6MoQhmAepBffIpjAYMofsGHBQ4dsXoPkWOuu976eRc","encapsulated":"JEAFdkKyYiUptpkD2OuKRY+neW7ByGlbklJhcmjeuzs=","format":1,"names":["removed","seed"],"recipient":"watch","revision":1,"sender":"phone","state":{"exact.state.liked":"true"}}"#
        let envelope = try JSONDecoder().decode(WatchEnvelope.self, from: Data(retained.utf8))
        let values = try XCTUnwrap(try envelope.open(recipient: "watch", key: key)["values"] as? [String: Any])
        XCTAssertEqual(values["seed"] as? String, "synthetic/private/seed")
        XCTAssertEqual(values["exact.state.liked"] as? String, "true")
        XCTAssertTrue(values["removed"] is NSNull)

        let snapshot: [String: Any] = ["sender": "phone", "revision": 1, "values": ["seed": "fixture"]]
        let sealed = try WatchEnvelope.seal(snapshot: snapshot, recipient: "watch", publicKey: key.publicKey.rawRepresentation)
        XCTAssertEqual(try Frozen1.open(WatchEnvelope.wireData(sealed), key: key, expectedHeader: Frozen1.header), Data(#"{"seed":"fixture"}"#.utf8))
        XCTAssertEqual(try Frozen1.open(WatchEnvelope.outerData(sealed), key: key, expectedHeader: Frozen1.header), Data(#"{"seed":"fixture"}"#.utf8))
        // Slashes in state stay authenticated with Foundation's frozen header encoding even when outerData omits slash escaping.
        let slashSnapshot: [String: Any] = ["sender": "phone", "revision": 1, "values": ["seed": "fixture/slash", "exact.state.liked": "a/b/c"]]
        let slashSealed = try WatchEnvelope.seal(snapshot: slashSnapshot, recipient: "watch", publicKey: key.publicKey.rawRepresentation)
        XCTAssertEqual(try Frozen1.open(WatchEnvelope.outerData(slashSealed), key: key), Data(#"{"seed":"fixture\/slash"}"#.utf8))
    }

    func testFormat2SealsAndAuthenticatesItsHeader() throws {
        guard #available(macOS 26, iOS 26, *) else { throw XCTSkip("X-Wing requires OS 26") }
        let key = try XWingMLKEM768X25519.PrivateKey()
        let snapshot: [String: Any] = ["sender": "phone", "revision": 1,
            "values": ["seed": "synthetic-private-seed", "exact.state.liked": "true"]]
        let sealed = try WatchEnvelope.seal(snapshot: snapshot, recipient: "watch", format: .two, publicKey: key.publicKey.rawRepresentation)
        let data = try WatchEnvelope.wireData(sealed)
        XCTAssertEqual(sealed.format, 2)
        XCTAssertEqual(sealed.encapsulated.count, 1_120)
        XCTAssertEqual(key.publicKey.rawRepresentation.count, 1_216)
        XCTAssertEqual(key.seedRepresentation.count, 32)
        XCTAssertFalse(String(decoding: data, as: UTF8.self).contains("synthetic-private-seed"))
        let values = try XCTUnwrap(try sealed.open(recipient: "watch", seed: key.seedRepresentation)["values"] as? [String: Any])
        XCTAssertEqual(values["seed"] as? String, "synthetic-private-seed")
        XCTAssertEqual(values["exact.state.liked"] as? String, "true")
        let fields = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        let changes: [String: Any] = ["revision": 2, "state": ["exact.state.liked": "false"],
                                      "names": ["other"], "sender": "another-phone", "recipient": "another-watch"]
        for (name, value) in changes {
            var tampered = fields
            tampered[name] = value
            let envelope = try JSONDecoder().decode(WatchEnvelope.self, from: JSONSerialization.data(withJSONObject: tampered))
            XCTAssertThrowsError(try envelope.open(recipient: envelope.recipient, seed: key.seedRepresentation), name)
        }
    }

    func testATamperedFormatFieldIsRefused() throws {
        guard #available(macOS 26, iOS 26, *) else { throw XCTSkip("X-Wing requires OS 26") }
        let key = Curve25519.KeyAgreement.PrivateKey()
        let hybrid = try XWingMLKEM768X25519.PrivateKey()
        let snapshot: [String: Any] = ["sender": "phone", "revision": 1, "values": ["seed": "fixture"]]
        for (format, publicKey, forged) in [
            (WatchEnvelope.Format.one, key.publicKey.rawRepresentation, 2),
            (.two, hybrid.publicKey.rawRepresentation, 1)
        ] {
            let sealed = try WatchEnvelope.seal(snapshot: snapshot, recipient: "watch", format: format, publicKey: publicKey)
            var fields = try XCTUnwrap(JSONSerialization.jsonObject(with: WatchEnvelope.wireData(sealed)) as? [String: Any])
            fields["format"] = forged
            let envelope = try JSONDecoder().decode(WatchEnvelope.self, from: JSONSerialization.data(withJSONObject: fields))
            XCTAssertThrowsError(try envelope.open(recipient: "watch", key: key, seed: hybrid.seedRepresentation))
        }
    }

    /// A store in its own app group directory, as a watch or phone process has it.
    private func withStore(_ body: (WatchStore, Data, URL) throws -> Void) throws {
        let plan = try fixturePlan("WATCH_SYNC")
        let receipt = try XCTUnwrap(try JSONSerialization.jsonObject(with: Runtime.bakedCompat()) as? [String: Any])
        let app = try XCTUnwrap((receipt["inputs"] as? [String: Any])?["app"] as? String)
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_WATCH_SYNC_PLAN"])
        let root = URL(fileURLWithPath: path).deletingLastPathComponent().appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let variables = ["HOME": root.path, "EXACT_APP_GROUP_ROOT": root.path, "EXACT_APP_GROUP_APP": app, "EXACT_AGENT": "1", "EXACT_AGENT_STORAGE": "sealed", "EXACT_STORE": "memory"]
        let saved = variables.keys.map { ($0, getenv($0).map { String(cString: $0) }) }
        for (key, value) in variables { setenv(key, value, 1) }
        defer {
            for (key, value) in saved { if let value { setenv(key, value, 1) } else { unsetenv(key) } }
            try? FileManager.default.removeItem(at: root)
        }
        try body(WatchStore(app: app, policy: ["state": ["favourite"], "secrets": ["seed"]], plan: plan, grants: "secret.keep seed"), plan, root)
    }

    private final class KeyItems {
        var items: [String: Data] = [:]
        var trace: [String] = []
        var refuse: String?
        var beforeDelete: () -> Void = {}
        var afterStage: () -> Void = {}
        let domain = "watch-sync-test." + UUID().uuidString
        lazy var defaults = UserDefaults(suiteName: domain)!
        lazy var markerURL = FileManager.default.temporaryDirectory.appendingPathComponent(domain).appendingPathComponent("marker")
        var stagedURL: URL { WatchKey.stagedURL(for: markerURL) }
        var files: WatchFiles {
            let local = WatchFiles.local(markerURL: markerURL)
            return WatchFiles(
                readMarker: local.readMarker,
                writeMarker: local.writeMarker,
                readStaged: local.readStaged,
                writeStaged: { data in
                    try local.writeStaged(data)
                    self.afterStage()
                },
                deleteStaged: local.deleteStaged)
        }
        deinit {
            defaults.removePersistentDomain(forName: domain)
            try? FileManager.default.removeItem(at: markerURL.deletingLastPathComponent())
        }

        private func operation(_ description: String) throws {
            trace.append(description)
            if refuse == description { throw WatchEnvelope.Failure.keychain }
        }
        var keys: WatchKeychain {
            WatchKeychain(read: { account in
                try self.operation("read " + account)
                return self.items[account]
            }, add: { account, bytes in
                try self.operation("add " + account.components(separatedBy: ".")[0])
                XCTAssertNil(self.items.updateValue(bytes, forKey: account))
            }, rename: { account, scoped in
                try self.operation("rename " + account)
                let bytes = try XCTUnwrap(self.items.removeValue(forKey: account))
                XCTAssertNil(self.items.updateValue(bytes, forKey: scoped))
            }, delete: { account in
                try self.operation("delete " + (account ?? "service"))
                self.beforeDelete()
                if let account { self.items.removeValue(forKey: account) } else { self.items.removeAll() }
            }, deleteScoped: {
                try self.operation("delete scoped")
                self.items = self.items.filter { account, _ in account == "recipient" }
            })
        }
        func read() throws -> WatchKey? {
            try WatchKey.read(defaults: defaults, keys: keys, files: files)
        }
        func readCandidates(_ envelope: WatchEnvelope) throws -> WatchKey.ReceiveState {
            try WatchKey.readCandidates(defaults: defaults, keys: keys, files: files, envelope: envelope)
        }
        func load(reconcilePending: Bool = false) throws -> WatchKey {
            try WatchKey.load(defaults: defaults, keys: keys, files: files, reconcilePending: reconcilePending).key
        }
        func loadResult(reconcilePending: Bool, retained: () -> WatchEnvelope?) throws -> (key: WatchKey, deferred: Bool) {
            try WatchKey.load(defaults: defaults, keys: keys, files: files, reconcilePending: reconcilePending, retained: retained)
        }
        @discardableResult
        func retire(_ key: WatchKey) -> WatchKey.Retirement { key.retire(in: keys, files: files, defaults: defaults) }
    }

    /// WCSession and the app, as `WatchReceiver` sees them.
    private final class Wire {
        let key = Curve25519.KeyAgreement.PrivateKey()
        let items = KeyItems()
        let installation: String
        var contexts: [[String: Any]] = []
        var retained: Data?
        /// Nil while WCSession has yet to answer.
        var activation: WatchReceive.Event? = .activated
        var retainedReads = 0
        var keyLoads = 0
        var opened: [Bool] = []
        var refreshes = 0
        /// Each publication's outcome, in order; past its end, WCSession takes the key.
        var publications: [Bool] = []
        /// The phone received the key.
        var published: () -> Void = {}
        var timers: [() -> Void] = []
        var boot: () -> Void = {}
        var refresh: () -> Void = {}
        init(installation: String = UUID().uuidString) {
            self.installation = installation
            items.defaults.set(installation, forKey: WatchKey.marker)
            items.items["recipient.\(installation)"] = key.rawRepresentation
        }
        func receiver(_ store: WatchStore) -> WatchReceiver {
            WatchReceiver(ports: .init(
                activate: { self.activation }, retained: { self.retainedReads += 1; return self.retained }, store: { store },
                readKeys: { envelope in self.keyLoads += 1; return try self.items.readCandidates(envelope) },
                stage: { try self.items.files.writeStaged($0) },
                retire: { self.items.retire($0) },
                provision: self.items.loadResult,
                open: { result in
                    if case .success = result { self.opened.append(true); self.boot() } else { self.opened.append(false) }
                },
                refresh: { self.refreshes += 1; self.refresh() }, reloadComplications: {},
                publish: { context in
                    self.contexts.append(context)
                    let taken = self.publications.isEmpty || self.publications.removeFirst()
                    if taken { self.published() }
                    return taken ? .published : .retryable
                },
                schedule: { _, work in self.timers.append(work) }))
        }
        func hold(_ sender: String, _ revision: Int, seed: Any = "seed", favourite: Bool, format: WatchEnvelope.Format = .one) throws {
            let snapshot: [String: Any] = ["sender": sender, "revision": revision, "values": ["seed": seed, "exact.state.favourite": "\(favourite)"]]
            let publicKey = try format == .one ? key.publicKey.rawRepresentation : XCTUnwrap(items.read()?.publicKey2)
            retained = try WatchEnvelope.wireData(WatchEnvelope.seal(snapshot: snapshot, recipient: installation, format: format, publicKey: publicKey))
        }
    }

    private func favourite(_ session: HeadlessSession) throws -> Bool? {
        let state = try JSONSerialization.jsonObject(with: Data(session.agent("{\"op\":\"state\"}").utf8)) as? [String: Any]
        return (state?["slots"] as? [String: Any])?["favourite"] as? Bool
    }

    private func installedValues(_ store: WatchStore) throws -> [String: Any] {
        let key = Curve25519.KeyAgreement.PrivateKey()
        let envelope = try store.request("snapshot", fields: ["sender": "fixture", "recipient": "fixture",
            "publicKey": key.publicKey.rawRepresentation.base64EncodedString()])
        let bytes = try JSONSerialization.data(withJSONObject: envelope)
        let sealed = try JSONDecoder().decode(WatchEnvelope.self, from: bytes)
        return try XCTUnwrap(try sealed.open(recipient: "fixture", key: key)["values"] as? [String: Any])
    }

    func testStoreCallbackReturnsOnlyTheSealedEnvelope() throws {
        try withStore { store, plan, root in
            _ = try store.request("apply", fields: ["snapshot": ["sender": "fixture", "revision": 1,
                "values": ["seed": "synthetic-private-seed", "exact.state.favourite": "true"]]])
            let key = Curve25519.KeyAgreement.PrivateKey()
            let response = try store.request("snapshot", fields: ["sender": "fixture", "recipient": "watch", "publicKey": key.publicKey.rawRepresentation.base64EncodedString()])
            XCTAssertNil(response["values"])
            let bytes = try JSONSerialization.data(withJSONObject: response)
            XCTAssertFalse(String(decoding: bytes, as: UTF8.self).contains("synthetic-private-seed"))
            let envelope = try JSONDecoder().decode(WatchEnvelope.self, from: bytes)
            let values = try XCTUnwrap(try envelope.open(recipient: "watch", key: key)["values"] as? [String: Any])
            XCTAssertEqual(values["seed"] as? String, "synthetic-private-seed")
            XCTAssertEqual(values["exact.state.favourite"] as? String, "true")
            XCTAssertThrowsError(try store.request("snapshot", fields: ["sender": "fixture"]))

            let cache = try WidgetTimelineCache(root: root, kind: "account", generation: "one")
            _ = try cache.resolve { Data("account A".utf8) }
            _ = try store.request("apply", fields: ["snapshot": ["sender": "fixture", "revision": 2,
                "values": ["seed": NSNull(), "exact.state.favourite": "false"]]])
            enum Offline: Error { case unavailable }
            let loggedOut = try WidgetTimelineCache(root: root, kind: "account", generation: "one")
            XCTAssertThrowsError(try loggedOut.resolve { throw Offline.unavailable }, "logout must invalidate account A's cached complication")
            XCTAssertFalse(cache.isCurrent)

            _ = try store.request("apply", fields: ["snapshot": ["sender": "fixture", "revision": 3,
                "values": ["seed": "account B", "exact.state.favourite": "true"]]])
            let next = try WidgetTimelineCache(root: root, kind: "account", generation: "one")
            _ = try next.resolve { Data("account B".utf8) }
            let removed = WatchStore(app: store.app, policy: ["state": [], "secrets": []], plan: plan, grants: "")
            _ = try removed.request("cleanup")
            let retired = try WidgetTimelineCache(root: root, kind: "account", generation: "one")
            XCTAssertThrowsError(try retired.resolve { throw Offline.unavailable }, "retirement must invalidate account B's cached complication")
            XCTAssertFalse(next.isCurrent)
        }
    }

    /// Activation may never complete. Both a first launch and an offline restart
    /// boot on the local store; a later context replaces it in the live session.
    func testReadersOpenWithoutActivationThenImportTheRetainedContext() throws {
        // The scene's first phase and the boot's request arrive in either order.
        for early in [[WatchReceive.Event.launch, .scene(active: true)], [.scene(active: true), .launch]] {
            for stored in [false, true] {
                try withStore { store, plan, _ in
                    if stored {
                        _ = try store.request("apply", fields: ["snapshot": ["sender": "phone", "revision": 1, "values": ["seed": "seed", "exact.state.favourite": "true"]]])
                    }
                    let wire = Wire(), receiver = wire.receiver(store)
                    wire.activation = nil
                    try wire.hold("phone", 2, seed: NSNull(), favourite: false)
                    func seed() throws -> String? {
                        let envelope = try store.request("snapshot", fields: ["sender": "watch", "recipient": "watch",
                            "publicKey": wire.key.publicKey.rawRepresentation.base64EncodedString()])
                        let bytes = try JSONSerialization.data(withJSONObject: envelope)
                        let sealed = try JSONDecoder().decode(WatchEnvelope.self, from: bytes)
                        let values = try XCTUnwrap(try sealed.open(recipient: "watch", key: wire.key)["values"] as? [String: Any])
                        return values["seed"] as? String
                    }
                    var session: HeadlessSession?
                    wire.boot = {
                        do {
                            session = try HeadlessSession(plan: plan, size: CGSize(width: 200, height: 200))
                        } catch { XCTFail("\(error)") }
                    }
                    for event in early + [.scene(active: false), .scene(active: true), .retry] { receiver.feed(event) }
                    XCTAssertEqual(wire.opened, [true], "activation kept the local store closed")
                    let live = try XCTUnwrap(session)
                    XCTAssertEqual(try self.favourite(live), stored)
                    XCTAssertEqual(try seed(), stored ? "seed" : nil)
                    XCTAssertEqual(wire.retainedReads, 0, "the retained context is unavailable before activation")
                    XCTAssertEqual(wire.keyLoads, 0, "local readers do not need the transport's key")
                    try live.refresh()
                    wire.refresh = {
                        do { _ = try live.storeChanged() } catch { XCTFail("\(error)") }
                    }
                    receiver.feed(.subscribed)
                    receiver.feed(.activated)
                    XCTAssertEqual(wire.opened, [true], "activation reopened the readers")
                    XCTAssertEqual(wire.refreshes, 1)
                    XCTAssertEqual(try self.favourite(live), false)
                    XCTAssertNil(try seed(), "the applied removal left the old secret readable")
                    receiver.feed(.context)
                    XCTAssertEqual(wire.refreshes, 1, "the same context refreshed twice")
                    let offline = Wire()
                    offline.activation = nil
                    offline.receiver(store).feed(.launch)
                    XCTAssertEqual(offline.opened, [true])
                    let restarted = try HeadlessSession(plan: plan, size: CGSize(width: 200, height: 200))
                    XCTAssertEqual(try self.favourite(restarted), false)
                    XCTAssertNil(try seed(), "an offline restart restored a removed secret")
                }
            }
        }
    }

    /// An import the store fails leaves an unfinished journal. The same process tries
    /// again, and the accepted phone's snapshot finishes a replacement phone's import.
    func testAFailedImportIsRetriedWithoutARestart() throws {
        try withStore { store, plan, root in
            _ = try store.request("apply", fields: ["snapshot": ["sender": "fixture", "revision": 4, "values": ["seed": "account A", "exact.state.favourite": "true"]]])
            let secret = root.appendingPathComponent("Library/Caches/exact/\(store.app)/agent/sealed/secrets/seed")
            let saved = secret.appendingPathExtension("saved")
            try FileManager.default.moveItem(at: secret, to: saved)
            try FileManager.default.createDirectory(at: secret, withIntermediateDirectories: false)

            let wire = Wire(), receiver = wire.receiver(store)
            var booted = false
            wire.boot = {
                do {
                    let session = try HeadlessSession(plan: plan, size: CGSize(width: 200, height: 200))
                    XCTAssertEqual(try self.favourite(session), true)
                    booted = true
                } catch { XCTFail("\(error)") }
            }
            try wire.hold("replacement", 5, seed: "account B", favourite: false)
            receiver.feed(.scene(active: true))
            receiver.feed(.launch)
            XCTAssertEqual(wire.opened, [false], "a store with an unfinished import opened")
            XCTAssertFalse(store.ready())
            XCTAssertEqual(wire.timers.count, 1, "the failed import has no retry")
            // An older snapshot of the replacement cannot finish its import.
            try wire.hold("replacement", 4, seed: "older B", favourite: false)
            receiver.feed(.context)
            XCTAssertEqual(wire.opened, [false, false])

            try FileManager.default.removeItem(at: secret)
            try FileManager.default.moveItem(at: saved, to: secret)
            try wire.hold("fixture", 4, seed: "account A", favourite: true)
            wire.timers.first?()
            XCTAssertEqual(wire.opened, [false, false, true])
            XCTAssertTrue(booted)
            XCTAssertTrue(store.ready())
        }
    }

    /// An import that lands after the session booted reaches it: at once when it has
    /// subscribed, at subscription otherwise. A context already held changes nothing.
    func testAnImportAfterBootRefreshesTheSession() throws {
        try withStore { store, plan, _ in
            let wire = Wire(), receiver = wire.receiver(store)
            receiver.feed(.launch)
            XCTAssertEqual(wire.opened, [true])
            let session = try HeadlessSession(plan: plan, size: CGSize(width: 200, height: 200))
            try session.refresh()
            XCTAssertEqual(try favourite(session), false)
            var seen: [Bool?] = []
            wire.refresh = {
                do { _ = try session.storeChanged(); seen.append(try self.favourite(session)) } catch { XCTFail("\(error)") }
            }
            try wire.hold("phone", 1, favourite: true)
            receiver.feed(.context)
            XCTAssertEqual(seen, [], "the session has not subscribed")
            receiver.feed(.subscribed)
            XCTAssertEqual(seen, [true])
            receiver.feed(.context)
            receiver.feed(.scene(active: true))
            XCTAssertEqual(seen, [true], "a context already imported refreshed the session")
            try wire.hold("phone", 2, favourite: false)
            receiver.feed(.context)
            XCTAssertEqual(seen, [true, false])
        }
    }

    func testARejectedContextOrAFailedActivationOpensTheStore() throws {
        try withStore { store, plan, _ in
            for activation in [WatchReceive.Event.activated, .activationFailed] {
                let wire = Wire(), receiver = wire.receiver(store)
                wire.activation = activation
                wire.retained = Data("not an envelope".utf8)
                receiver.feed(.launch)
                XCTAssertEqual(wire.opened, [true])
                try HeadlessSession(plan: plan, size: CGSize(width: 200, height: 200)).refresh()
            }
        }
    }

    /// WatchConnectivity refuses the watch's first publication of its key while both
    /// apps stay active. Readers open meanwhile, the watch publishes again by itself,
    /// and the phone then sends the change it had no key for.
    func testAFailedKeyPublicationIsRetriedWhileBothAppsStayActive() throws {
        try withStore { store, _, _ in
            let wire = Wire(), receiver = wire.receiver(store)
            var keyed = false, sent: [Bool] = [], queued: [() -> Void] = []
            let sender = WatchSender(ports: .init(
                observeForeground: {}, activate: { .activated }, enqueue: { queued.append($0) },
                submit: { sent.append(keyed); return keyed ? .accepted : .refused(.noWatch) },
                report: { _ in }, schedule: { _, _ in }))
            func phone(_ event: WatchSend.Event) {
                sender.feed(event)
                while !queued.isEmpty { queued.removeFirst()() }
            }
            wire.publications = [false]
            wire.published = { keyed = true; phone(.peer) }

            phone(.changed)
            receiver.feed(.scene(active: true))
            receiver.feed(.launch)
            XCTAssertEqual(wire.opened, [true], "a failed publication kept readers closed")
            XCTAssertEqual(sent, [false])
            XCTAssertEqual(wire.timers.count, 1, "the failed publication has no retry")
            wire.timers.popLast()?()
            XCTAssertEqual(sent, [false, true], "the phone never received the key")
            XCTAssertTrue(wire.timers.isEmpty, "the key was published and a retry is still scheduled")
        }
    }

    /// A revision is spent once the dictionary WatchConnectivity is handed is known to
    /// fit, and given back when WatchConnectivity refuses it.
    func testARevisionIsSpentOnlyOnASnapshotWatchConnectivityTook() throws {
        try withStore { store, _, _ in
            let key = Curve25519.KeyAgreement.PrivateKey().publicKey.rawRepresentation
            let peer = try XCTUnwrap(WatchPeer(["installation": UUID().uuidString, "publicKey": key]))
            func stored(_ revision: Int, seed: String) throws {
                _ = try store.request("apply", fields: ["snapshot": ["sender": "other", "revision": revision, "values": ["seed": seed, "exact.state.favourite": "true"]]])
            }
            var handed: [Int] = []
            func submit(fail: Bool = false) -> WatchSend.Submitted {
                store.submit(sender: "phone", peer: peer) { context in
                    struct Refused: Error {}
                    if fail { throw Refused() }
                    let data = try XCTUnwrap(context["snapshot"] as? Data)
                    XCTAssertLessThanOrEqual(try PropertyListSerialization.data(fromPropertyList: context, format: .binary, options: 0).count, WatchEnvelope.limit)
                    handed.append(try XCTUnwrap((JSONSerialization.jsonObject(with: data) as? [String: Any])?["revision"] as? Int))
                }
            }
            func result(_ submitted: WatchSend.Submitted) -> String { "\(submitted)" }
            try stored(1, seed: "small")
            XCTAssertEqual(result(submit(fail: true)), "failed")
            XCTAssertEqual(result(submit()), "accepted")
            XCTAssertEqual(handed, [1], "the revision of a send WatchConnectivity refused was not given back")
            try stored(2, seed: String(repeating: "s", count: 50_000))
            XCTAssertEqual(result(submit()), "refused(ExactWatchSync.WatchSend.Refusal.oversized)")
            XCTAssertEqual(handed, [1], "an oversized snapshot was handed over")
            try stored(3, seed: "small again")
            XCTAssertEqual(result(submit()), "accepted"); XCTAssertEqual(result(submit()), "accepted"); XCTAssertEqual(handed, [1, 2])
            try stored(4, seed: "changed"); XCTAssertEqual(result(submit()), "accepted")
            XCTAssertEqual(handed, [1, 2, 3], "a revision was spent on a snapshot that never left")
        }
    }

    func testKeyLoadTable() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        let items = KeyItems()
        let id = UUID().uuidString
        let classic = Curve25519.KeyAgreement.PrivateKey()
        items.defaults.set(id, forKey: WatchKey.marker)
        items.items["recipient"] = classic.rawRepresentation
        let reads = ["read recipient.\(id)", "read recipient2.\(id)"]
        let legacyReads = reads + ["read recipient"]
        items.refuse = "rename recipient"
        XCTAssertThrowsError(try items.load())
        XCTAssertEqual(items.trace, legacyReads + ["delete scoped", "rename recipient"])
        XCTAssertEqual(items.items, ["recipient": classic.rawRepresentation])

        items.trace = []
        items.refuse = "add recipient2"
        XCTAssertThrowsError(try items.load())
        XCTAssertEqual(items.trace, legacyReads + ["delete scoped", "rename recipient", "add recipient2"])
        XCTAssertEqual(items.items, ["recipient.\(id)": classic.rawRepresentation])

        items.trace = []
        items.refuse = nil
        let both = try items.load()
        XCTAssertEqual(both.installation, id)
        XCTAssertEqual(items.trace, legacyReads + ["add recipient2"])
        XCTAssertEqual(both.key?.rawRepresentation, classic.rawRepresentation)
        XCTAssertEqual(Set(try both.context().keys), ["installation", "publicKey", "publicKey2"])

        items.trace = []
        items.refuse = reads[0]
        XCTAssertThrowsError(try items.load())
        XCTAssertEqual(items.trace, [reads[0]])
        items.refuse = nil
        let good = items.items
        for account in ["recipient.\(id)", "recipient2.\(id)"] {
            items.items = good
            items.items[account] = Data()
            items.trace = []
            XCTAssertThrowsError(try items.load())
            XCTAssertEqual(items.trace, reads)
        }
        items.items = good
        XCTAssertEqual(items.retire(both), .complete)
        items.trace = []
        XCTAssertEqual(Set(try items.load().context().keys), ["installation", "publicKey2"])
        XCTAssertEqual(items.trace, legacyReads)

        // The old marker can survive a crash after any Keychain operation.
        for refused in ["delete service", "add recipient", "add recipient2"] {
            for markerSurvives in [true, false] {
                items.items = [:]
                try Data(id.utf8).write(to: items.markerURL)
                items.refuse = refused
                XCTAssertThrowsError(try items.load(), refused)
                if markerSurvives { try Data(id.utf8).write(to: items.markerURL) }
                items.refuse = nil
                let recovered = try items.load()
                XCTAssertNotEqual(recovered.installation, id)
                XCTAssertEqual(Set(try recovered.context().keys), ["installation", "publicKey", "publicKey2"])
            }
        }
        try Data(id.utf8).write(to: items.markerURL)
        XCTAssertNotEqual(try items.load().installation, id, "a crash after both adds can leave the old marker")
        // A corrupt marker file throws without touching the Keychain (W6).
        let beforeCorrupt = items.items
        for corrupt in ["not-a-uuid", "\(id)\nhistory \(id)\nhistory \(id)", "\(id)\nhistory all\nhistory \(id)"] {
            try Data(corrupt.utf8).write(to: items.markerURL)
            items.trace = []
            XCTAssertThrowsError(try items.read(), corrupt)
            XCTAssertThrowsError(try items.load(), corrupt)
            XCTAssertTrue(items.trace.isEmpty)
            XCTAssertEqual(items.items, beforeCorrupt)
        }
        // Reinstalling the watch app clears the app container's markers.
        try? FileManager.default.removeItem(at: items.markerURL)
        items.defaults.removeObject(forKey: WatchKey.marker)
        items.trace = []
        let reinstalled = try items.load()
        XCTAssertNotEqual(reinstalled.installation, id)
        XCTAssertEqual(items.trace, ["delete service", "add recipient", "add recipient2"])
        XCTAssertEqual(Set(items.items.keys), ["recipient.\(reinstalled.installation)", "recipient2.\(reinstalled.installation)"])
    }

    func testMixedVersionsAndRetainedUpgrade() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        try withStore { store, _, _ in
            let id = UUID().uuidString
            let wire = Wire(installation: id)
            wire.items.items = ["recipient": wire.key.rawRepresentation]
            let classic = wire.key.publicKey.rawRepresentation
            // A watch on the old binary announces only the classic key.
            let oldWatch = try XCTUnwrap(WatchPeer(["installation": id, "publicKey": classic]))
            var retained: Data?
            XCTAssertEqual(store.submit(sender: "phone", peer: oldWatch) { context in
                XCTAssertEqual(Set(context.keys), ["snapshot"])
                retained = try XCTUnwrap(context["snapshot"] as? Data)
                XCTAssertNoThrow(try Frozen1.open(XCTUnwrap(retained), key: wire.key))
            }.result, "accepted")
            let fromOldPhone = try Frozen1.seal(recipient: id, revision: 2, publicKey: classic, favourite: true)
            wire.retained = fromOldPhone
            let receiver = wire.receiver(store)
            wire.items.beforeDelete = {
                XCTAssertEqual(try? self.installedValues(store)["exact.state.favourite"] as? String, "true")
            }
            receiver.feed(.launch)
            XCTAssertEqual(wire.items.items["recipient.\(id)"], wire.key.rawRepresentation)
            XCTAssertNil(wire.items.items["recipient"])
            XCTAssertEqual(Set(try XCTUnwrap(wire.contexts.last).keys), ["installation", "publicKey", "publicKey2"])
            XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "true")
            try wire.hold("phone", 3, favourite: false, format: .two)
            receiver.feed(.context)
            wire.items.beforeDelete = {}
            XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "false")
            XCTAssertEqual(wire.contexts.count, 2)
            XCTAssertEqual(Set(try XCTUnwrap(wire.contexts.last).keys), ["installation", "publicKey2"])

            // The old parser retains its warm cache when a publication omits publicKey.
            let warmCache = (wire.contexts.last?["publicKey"] as? Data) ?? classic
            let newFromOldPhone = try Frozen1.seal(recipient: id, revision: 4, publicKey: warmCache, favourite: true)
            let installed = try XCTUnwrap(wire.items.read())
            let restarted = wire.receiver(store)
            restarted.feed(.launch)
            for bytes in [fromOldPhone, newFromOldPhone] {
                let envelope = try JSONDecoder().decode(WatchEnvelope.self, from: bytes)
                XCTAssertThrowsError(try installed.decrypt(envelope))
                wire.retained = bytes
                restarted.feed(.context)
                XCTAssertFalse(restarted.state.held)
            }
            XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "false")

            try? FileManager.default.removeItem(at: wire.items.markerURL)
            wire.items.defaults.removeObject(forKey: WatchKey.marker)
            let replacement = try wire.items.load()
            XCTAssertNotEqual(replacement.installation, id)
            let newKey = try XCTUnwrap(replacement.key)
            let fresh = try Frozen1.seal(recipient: replacement.installation, revision: 5, publicKey: newKey.publicKey.rawRepresentation, favourite: true)
            XCTAssertEqual(try store.receive(fresh, read: wire.items.readCandidates, stage: { try wire.items.files.writeStaged($0) }, retire: { _ in XCTFail("format 1 retired its own key"); return .complete }).0, .applied)
        }
    }

    func testARollbackCannotRestoreFormatOneToARetiredInstallation() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        let items = KeyItems()
        let id = UUID().uuidString
        items.defaults.set(id, forKey: WatchKey.marker)
        items.items["recipient"] = Curve25519.KeyAgreement.PrivateKey().rawRepresentation
        let upgraded = try items.load()
        XCTAssertEqual(items.retire(upgraded), .complete)

        // The old binary added a key but its new installation marker did not persist.
        let rollback = Curve25519.KeyAgreement.PrivateKey()
        items.items["recipient"] = rollback.rawRepresentation
        let afterRollback = try XCTUnwrap(items.read())
        XCTAssertEqual(afterRollback.installation, id)
        XCTAssertEqual(Set(try afterRollback.context().keys), ["installation", "publicKey2"])
        let envelope = try Frozen1.seal(recipient: id, revision: 2,
            publicKey: rollback.publicKey.rawRepresentation, favourite: true)
        XCTAssertThrowsError(try afterRollback.decrypt(JSONDecoder().decode(WatchEnvelope.self, from: envelope)))

        items.items.removeValue(forKey: "recipient2.\(id)")
        XCTAssertNil(try items.read())
        let replacement = try items.load()
        XCTAssertNotEqual(replacement.installation, id)
        XCTAssertNotNil(replacement.key)
        XCTAssertNil(items.items["recipient"])

        // R3-A2 / R5-A2: interrupted replacement followed by an interrupted rollback must not
        // let the upgraded binary adopt an unscoped legacy key under the retired ID,
        // whether the replacement's Curve25519 key survived or was also lost.
        XCTAssertEqual(items.retire(replacement), .complete)
        let retired = replacement.installation
        items.items.removeValue(forKey: "recipient2.\(retired)")
        items.refuse = "add recipient2"
        XCTAssertThrowsError(try items.load())
        items.refuse = nil
        XCTAssertEqual(items.items.count, 1, "replacement Curve25519 key survived add recipient2 failure")
        // Crash leaves the retired UUID in UserDefaults while the replacement key survives.
        items.defaults.set(retired, forKey: WatchKey.marker)
        // Rolled-back binary creates unscoped `recipient` and stops before updating UserDefaults.
        let rolledBack = Curve25519.KeyAgreement.PrivateKey()
        items.items["recipient"] = rolledBack.rawRepresentation
        let seen = try items.read()
        XCTAssertNotEqual(seen?.installation, retired)
        let recovered = try items.load()
        XCTAssertNotEqual(recovered.installation, retired)
        XCTAssertNil(items.items["recipient"])

        // Same sequence when the replacement keys were also absent before rollback.
        items.items = [:]
        items.defaults.set(retired, forKey: WatchKey.marker)
        items.items["recipient"] = rolledBack.rawRepresentation
        XCTAssertNotEqual(try items.read()?.installation, retired)
        let recoveredEmpty = try items.load()
        XCTAssertNotEqual(recoveredEmpty.installation, retired)
        XCTAssertNil(items.items["recipient"])

        // A distinct unretired rollback preserves prior retirement history in the marker.
        let distinct = UUID().uuidString
        items.items["recipient"] = rolledBack.rawRepresentation
        items.defaults.set(distinct, forKey: WatchKey.marker)
        let adopted = try items.load()
        XCTAssertEqual(adopted.installation, distinct)
        XCTAssertTrue(adopted.history.contains(retired))
        items.defaults.set(retired, forKey: WatchKey.marker)
        items.items["recipient"] = rolledBack.rawRepresentation
        XCTAssertEqual(try items.read()?.installation, distinct)

        // Past the 32-installation history bound, the marker saturates permanently and refuses all legacy adoption.
        var current = adopted
        for _ in 0...WatchKey.RetiredHistory.limit {
            XCTAssertEqual(items.retire(current), .complete)
            items.items.removeValue(forKey: "recipient2.\(current.installation)")
            current = try items.load()
        }
        XCTAssertEqual(current.history, .all)
        let freshRollback = UUID().uuidString
        items.items["recipient"] = rolledBack.rawRepresentation
        items.defaults.set(freshRollback, forKey: WatchKey.marker)
        XCTAssertEqual(try items.read()?.installation, current.installation)
        let kept = try items.load()
        XCTAssertEqual(kept.installation, current.installation)
        XCTAssertNil(items.items["recipient"])
    }

    func testLargeGrantsDeliverFormat2AndOversizedRequestsStillRecordFloor() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        try withStore { store, plan, root in
            let wire = Wire(installation: UUID().uuidString)
            let offer = try wire.items.load().context()
            let hybrid = try XCTUnwrap(WatchPeer(offer))
            let classic = try XCTUnwrap(WatchPeer(["installation": wire.installation, "publicKey": offer["publicKey"]!]))
            let otherClassic = try XCTUnwrap(WatchPeer(["installation": UUID().uuidString, "publicKey": offer["publicKey"]!]))
            // Fits the 240,000-byte grants budget in format 1; advertising publicKey2 must still deliver format 2.
            let largeGrants = "secret.keep seed\nenv.read " + String(repeating: "a", count: 239_000)
            let large = WatchStore(app: store.app, policy: store.policy, plan: plan, grants: largeGrants)
            var delivered: [Int] = []
            let capture: ([String: Any]) throws -> Void = { context in
                XCTAssertEqual(Set(context.keys), ["snapshot"])
                XCTAssertLessThanOrEqual(try PropertyListSerialization.data(fromPropertyList: context, format: .binary, options: 0).count, WatchEnvelope.limit)
                let envelope = try JSONDecoder().decode(WatchEnvelope.self, from: XCTUnwrap(context["snapshot"] as? Data))
                delivered.append(envelope.format)
            }
            XCTAssertEqual(large.submit(sender: "phone", peer: otherClassic, hand: capture).result, "accepted")
            XCTAssertEqual(large.submit(sender: "phone", peer: hybrid, hand: capture).result, "accepted")
            XCTAssertEqual(delivered, [1, 2])
            let refuseFormat1: ([String: Any]) throws -> Void = { _ in XCTFail("a format-1 snapshot left the phone") }
            XCTAssertEqual(large.submit(sender: "phone", peer: classic, hand: refuseFormat1).result, "noWatch")
            let restartedLarge = WatchStore(app: store.app, policy: store.policy, plan: plan, grants: largeGrants)
            XCTAssertEqual(restartedLarge.submit(sender: "phone", peer: classic, hand: refuseFormat1).result, "noWatch")

            // A request whose grants exceed the 240,000-byte budget still records a usable offer.
            let wire2 = Wire(installation: UUID().uuidString)
            let offer2 = try wire2.items.load().context()
            let hybrid2 = try XCTUnwrap(WatchPeer(offer2))
            let classic2 = try XCTUnwrap(WatchPeer(["installation": wire2.installation, "publicKey": offer2["publicKey"]!]))
            let oversizedGrants = "secret.keep seed\nenv.read " + String(repeating: "a", count: 241_000)
            let oversized = WatchStore(app: store.app, policy: store.policy, plan: plan, grants: oversizedGrants)
            XCTAssertEqual(oversized.submit(sender: "phone", peer: hybrid2, hand: refuseFormat1).result, "failed")
            XCTAssertEqual(store.submit(sender: "phone", peer: classic2, hand: refuseFormat1).result, "noWatch")
            let restarted = WatchStore(app: store.app, policy: store.policy, plan: plan, grants: store.grants)
            XCTAssertEqual(restarted.submit(sender: "phone", peer: classic2, hand: refuseFormat1).result, "noWatch")

            // When floor storage is also unavailable during an oversized submit, the process
            // remembers the installation until storage recovers.
            let floor = root.appendingPathComponent("Library/Caches/exact/\(store.app)/agent/sealed/kv/exact.watch/mzwg633s")
            try FileManager.default.removeItem(at: floor)
            try FileManager.default.createDirectory(at: floor, withIntermediateDirectories: true)
            let second = WatchStore(app: store.app, policy: store.policy, plan: plan, grants: oversizedGrants)
            XCTAssertEqual(second.submit(sender: "phone", peer: hybrid2, hand: refuseFormat1).result, "failed")
            XCTAssertEqual(second.submit(sender: "phone", peer: classic2, hand: refuseFormat1).result, "failed")
            try FileManager.default.removeItem(at: floor)
            XCTAssertEqual(second.submit(sender: "phone", peer: hybrid2, hand: refuseFormat1).result, "failed")
            XCTAssertEqual(restarted.submit(sender: "phone", peer: classic2, hand: refuseFormat1).result, "noWatch")
        }
    }

    func testACompletedRollbackBeforeRetirementPreservesItsRetainedSnapshot() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        try withStore { store, _, _ in
            let wire = Wire(installation: UUID().uuidString)
            let initial = try wire.items.load()
            XCTAssertNotNil(initial.key)
            XCTAssertNotNil(initial.seed)

            let rollbackId = UUID().uuidString
            let rollbackKey = Curve25519.KeyAgreement.PrivateKey()
            wire.items.items["recipient"] = rollbackKey.rawRepresentation
            wire.items.defaults.set(rollbackId, forKey: WatchKey.marker)
            let retained = try Frozen1.seal(recipient: rollbackId, revision: 1,
                publicKey: rollbackKey.publicKey.rawRepresentation, favourite: true)
            wire.retained = retained

            let preLoad = try XCTUnwrap(wire.items.read())
            XCTAssertEqual(preLoad.installation, rollbackId)
            XCTAssertNoThrow(try preLoad.decrypt(JSONDecoder().decode(WatchEnvelope.self, from: retained)))

            let receiver = wire.receiver(store)
            receiver.feed(.launch)
            XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "true")
            XCTAssertEqual(Set(wire.items.items.keys), ["recipient.\(rollbackId)", "recipient2.\(rollbackId)"])
            XCTAssertEqual(wire.contexts.last?["installation"] as? String, rollbackId)
            XCTAssertEqual(wire.contexts.last?["publicKey"] as? Data, rollbackKey.publicKey.rawRepresentation)
            XCTAssertNotNil(wire.contexts.last?["publicKey2"] as? Data)

            // Interrupted migration steps after another unretired rollback preserve the active legacy key.
            let secondId = UUID().uuidString
            let secondKey = Curve25519.KeyAgreement.PrivateKey()
            wire.items.items["recipient"] = secondKey.rawRepresentation
            wire.items.defaults.set(secondId, forKey: WatchKey.marker)
            let retained2 = try Frozen1.seal(recipient: secondId, revision: 2,
                publicKey: secondKey.publicKey.rawRepresentation, favourite: false)
            wire.retained = retained2
            for refused in ["delete scoped", "rename recipient", "add recipient2"] {
                wire.items.refuse = refused
                XCTAssertThrowsError(try wire.items.load(), refused)
                wire.items.refuse = nil
                let stillReadable = try XCTUnwrap(wire.items.read())
                XCTAssertEqual(stillReadable.installation, secondId)
                XCTAssertNoThrow(try stillReadable.decrypt(JSONDecoder().decode(WatchEnvelope.self, from: retained2)))
            }
            wire.receiver(store).feed(.launch)
            XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "false")
            XCTAssertEqual(Set(wire.items.items.keys), ["recipient.\(secondId)", "recipient2.\(secondId)"])

            // An unretired file marker whose scoped keys are absent still preserves a distinct
            // active legacy recipient created on rollback and imports its queued format-1 snapshot.
            wire.items.items = [:]
            let lostKeysId = UUID().uuidString
            let lostKeysLegacy = Curve25519.KeyAgreement.PrivateKey()
            wire.items.items["recipient"] = lostKeysLegacy.rawRepresentation
            wire.items.defaults.set(lostKeysId, forKey: WatchKey.marker)
            let retainedLostKeys = try Frozen1.seal(recipient: lostKeysId, revision: 3,
                publicKey: lostKeysLegacy.publicKey.rawRepresentation, favourite: true)
            wire.retained = retainedLostKeys
            let readableLostKeys = try XCTUnwrap(wire.items.read())
            XCTAssertEqual(readableLostKeys.installation, lostKeysId)
            XCTAssertNoThrow(try readableLostKeys.decrypt(JSONDecoder().decode(WatchEnvelope.self, from: retainedLostKeys)))
            // Also verify recovery if marker write fails before renaming the rollback key.
            let dir = wire.items.markerURL.deletingLastPathComponent()
            try FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: dir.path)
            defer { try? FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: dir.path) }
            XCTAssertThrowsError(try wire.items.load())
            XCTAssertEqual(wire.items.items["recipient"], lostKeysLegacy.rawRepresentation)
            XCTAssertEqual(try wire.items.read()?.installation, lostKeysId)
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: dir.path)

            wire.receiver(store).feed(.launch)
            XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "true")
            XCTAssertEqual(Set(wire.items.items.keys), ["recipient.\(lostKeysId)", "recipient2.\(lostKeysId)"])
            XCTAssertEqual(wire.contexts.last?["installation"] as? String, lostKeysId)

            // Matching-UUID interrupted rollback: UserDefaults keeps the unretired installation ID
            // beside a newly created legacy key. Re-upgrade reconciles retained snapshots sealed to
            // either the rollback key or the original scoped key before deleting the legacy item.
            let sameId = lostKeysId
            let sameScoped = try XCTUnwrap(wire.items.items["recipient.\(sameId)"])
            let sameScopedKey = try Curve25519.KeyAgreement.PrivateKey(rawRepresentation: sameScoped)
            let sameK2 = try XCTUnwrap(wire.items.items["recipient2.\(sameId)"])
            let interruptedKey = Curve25519.KeyAgreement.PrivateKey()
            wire.items.items["recipient"] = interruptedKey.rawRepresentation
            wire.items.defaults.set(sameId, forKey: WatchKey.marker)
            let retainedInterrupted = try Frozen1.seal(recipient: sameId, revision: 4,
                publicKey: interruptedKey.publicKey.rawRepresentation, favourite: false)
            wire.retained = retainedInterrupted
            XCTAssertNoThrow(try XCTUnwrap(wire.items.read()).decrypt(JSONDecoder().decode(WatchEnvelope.self, from: retainedInterrupted)))
            wire.receiver(store).feed(.launch)
            XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "false")
            XCTAssertEqual(Set(wire.items.items.keys), ["recipient.\(sameId)", "recipient2.\(sameId)"])
            XCTAssertEqual(wire.items.items["recipient2.\(sameId)"], sameK2)

            // Also works when the retained snapshot was sealed to the original scoped key.
            wire.items.items["recipient"] = interruptedKey.rawRepresentation
            wire.items.defaults.set(sameId, forKey: WatchKey.marker)
            wire.retained = try Frozen1.seal(recipient: sameId, revision: 5,
                publicKey: sameScopedKey.publicKey.rawRepresentation, favourite: true)
            wire.receiver(store).feed(.launch)
            XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "true")
            XCTAssertEqual(Set(wire.items.items.keys), ["recipient.\(sameId)", "recipient2.\(sameId)"])

            // Interrupted first upgrade (renamed to scoped key before atomic marker was written)
            // followed by a matching-UUID interrupted rollback must also preserve the retained snapshot.
            let firstWire = Wire(installation: UUID().uuidString)
            firstWire.items.items = ["recipient.\(firstWire.installation)": firstWire.key.rawRepresentation]
            let preMarkerRollback = Curve25519.KeyAgreement.PrivateKey()
            firstWire.items.items["recipient"] = preMarkerRollback.rawRepresentation
            firstWire.items.defaults.set(firstWire.installation, forKey: WatchKey.marker)
            firstWire.retained = try Frozen1.seal(recipient: firstWire.installation, revision: 6,
                publicKey: preMarkerRollback.publicKey.rawRepresentation, favourite: false)
            firstWire.receiver(store).feed(.launch)
            XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "false")
            XCTAssertEqual(Set(firstWire.items.items.keys), ["recipient.\(firstWire.installation)", "recipient2.\(firstWire.installation)"])

            // R7-B1: interrupted first upgrade + completed rollback keeps original retained snapshot.
            let b1Wire = Wire(installation: UUID().uuidString)
            b1Wire.items.items = ["recipient": b1Wire.key.rawRepresentation]
            let b1Dir = b1Wire.items.markerURL.deletingLastPathComponent()
            try FileManager.default.createDirectory(at: b1Dir, withIntermediateDirectories: true)
            try FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: b1Dir.path)
            XCTAssertThrowsError(try b1Wire.items.load())
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: b1Dir.path)
            XCTAssertNotNil(b1Wire.items.items["recipient"], "marker must be written before renaming recipient")
            b1Wire.items.refuse = "add recipient2"
            XCTAssertThrowsError(try b1Wire.items.load())
            b1Wire.items.refuse = nil
            let b1RollbackId = UUID().uuidString
            b1Wire.items.items["recipient"] = Curve25519.KeyAgreement.PrivateKey().rawRepresentation
            b1Wire.items.defaults.set(b1RollbackId, forKey: WatchKey.marker)
            b1Wire.retained = try Frozen1.seal(recipient: b1Wire.installation, revision: 7,
                publicKey: b1Wire.key.publicKey.rawRepresentation, favourite: true)
            b1Wire.receiver(store).feed(.launch)
            XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "true")
            XCTAssertEqual(Set(b1Wire.items.items.keys), ["recipient.\(b1RollbackId)", "recipient2.\(b1RollbackId)"])

            // Once retired, a subsequent completed rollback does not revive format 1.
            let second = try XCTUnwrap(wire.items.read())
            XCTAssertEqual(wire.items.retire(second), .complete)
            let thirdId = UUID().uuidString
            wire.items.items["recipient"] = Curve25519.KeyAgreement.PrivateKey().rawRepresentation
            wire.items.defaults.set(thirdId, forKey: WatchKey.marker)
            let resumed = try wire.items.load()
            XCTAssertEqual(resumed.installation, lostKeysId)
            XCTAssertNil(resumed.key)
            XCTAssertEqual(Set(wire.items.items.keys), ["recipient2.\(lostKeysId)"])
        }
    }

    func testAnOlderPhoneKeepsSyncingAfterTheWatchReupgrades() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        enum Defaults { case persisted, absent, stale }
        for defaults in [Defaults.persisted, .absent, .stale] {
            try withStore { store, _, _ in
                let wire = Wire()
                let initial = try wire.items.load()
                let rollbackId = UUID().uuidString
                let rollbackKey = Curve25519.KeyAgreement.PrivateKey()
                if defaults == .persisted {
                    wire.items.items.removeValue(forKey: "recipient.\(initial.installation)")
                    wire.items.defaults.set(rollbackId, forKey: WatchKey.marker)
                }
                if defaults == .stale { wire.items.defaults.set(initial.installation, forKey: WatchKey.marker) }
                wire.items.items["recipient"] = rollbackKey.rawRepresentation
                wire.retained = try Frozen1.seal(recipient: rollbackId, revision: 1,
                    publicKey: rollbackKey.publicKey.rawRepresentation, favourite: true)

                wire.receiver(store).feed(.launch)
                XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "true")
                XCTAssertEqual(Set(wire.items.items.keys), ["recipient.\(rollbackId)", "recipient2.\(rollbackId)"])
                XCTAssertEqual(wire.contexts.last?["installation"] as? String, rollbackId)
                XCTAssertEqual(wire.contexts.last?["publicKey"] as? Data, rollbackKey.publicKey.rawRepresentation)

                wire.retained = try Frozen1.seal(recipient: rollbackId, revision: 2,
                    publicKey: rollbackKey.publicKey.rawRepresentation, favourite: false)
                wire.receiver(store).feed(.launch)
                XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "false")
            }
        }
    }

    func testACompletedRollbackDiscardsPreviousKeysBeforeProvisioning() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        let items = KeyItems()
        let first = try items.load()
        XCTAssertEqual(items.retire(first), .complete)
        // Re-upgrading after a completed rollback while keys survive resumes the retired
        // installation and deletes the rollback's legacy item, keeping the Keychain bounded.
        for _ in 0..<3 {
            let rolled = UUID().uuidString
            let legacy = Curve25519.KeyAgreement.PrivateKey().rawRepresentation
            items.items["recipient"] = legacy
            items.defaults.set(rolled, forKey: WatchKey.marker)
            items.refuse = "delete recipient"
            XCTAssertThrowsError(try items.load())
            items.refuse = nil
            let resumed = try items.load()
            XCTAssertEqual(resumed.installation, first.installation)
            XCTAssertNil(resumed.key)
            XCTAssertEqual(Set(items.items.keys), ["recipient2.\(first.installation)"])
        }
        // If an interrupted first-ever upgrade left an orphaned scoped item before writing
        // the atomic marker, adopting a rollback clears it and stays within the two-item bound.
        try FileManager.default.removeItem(at: items.markerURL)
        let rollbackId = UUID().uuidString
        let legacy = Curve25519.KeyAgreement.PrivateKey().rawRepresentation
        items.items["recipient"] = legacy
        items.defaults.set(rollbackId, forKey: WatchKey.marker)
        items.refuse = "delete scoped"
        XCTAssertThrowsError(try items.load())
        XCTAssertEqual(items.items["recipient"], legacy)
        XCTAssertNil(items.items["recipient2.\(rollbackId)"])
        items.refuse = nil
        let upgraded = try items.load()
        XCTAssertEqual(upgraded.installation, rollbackId)
        XCTAssertEqual(upgraded.key?.rawRepresentation, legacy)
        XCTAssertEqual(Set(items.items.keys), ["recipient.\(rollbackId)", "recipient2.\(rollbackId)"])
    }

    func testAFormatOneSnapshotCannotSupersedeAFailedRetirement() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        try withStore { store, _, _ in
            let wire = Wire()
            let receiver = wire.receiver(store)
            try wire.hold("phone", 1, seed: "initial", favourite: true)
            receiver.feed(.scene(active: true))
            receiver.feed(.launch)
            try wire.hold("phone", 2, seed: "hybrid", favourite: false, format: .two)
            let envelope = try JSONDecoder().decode(WatchEnvelope.self, from: XCTUnwrap(wire.retained))
            XCTAssertNoThrow(try XCTUnwrap(wire.items.read()).decrypt(envelope))
            wire.items.refuse = "delete recipient.\(wire.installation)"
            receiver.feed(.context)
            XCTAssertTrue(receiver.state.held)
            XCTAssertTrue(receiver.state.keyOwed)
            XCTAssertEqual(try installedValues(store)["seed"] as? String, "initial")
            XCTAssertNotNil(wire.items.items["recipient.\(wire.installation)"])
            XCTAssertNil(try wire.items.read()?.key)

            try wire.hold("phone", 3, seed: "superseding", favourite: false)
            let classic = try XCTUnwrap(wire.retained)
            // Even while Keychain deletion is still failing, the recorded retirement refuses format 1.
            XCTAssertEqual(try store.receive(classic, read: wire.items.readCandidates, stage: { try wire.items.files.writeStaged($0) }, retire: { _ in XCTFail("format 1 retired"); return .complete }).0, .settled)
            XCTAssertEqual(try installedValues(store)["seed"] as? String, "initial")

            // On recovery, key deletion completes, publication drops publicKey, and revision 3 stays refused.
            wire.items.refuse = nil
            wire.receiver(store).feed(.launch)
            XCTAssertEqual(try installedValues(store)["seed"] as? String, "initial")
            XCTAssertNil(wire.items.items["recipient.\(wire.installation)"])
            XCTAssertNil(try wire.items.read()?.key)
            XCTAssertEqual(Set(try XCTUnwrap(wire.contexts.last).keys), ["installation", "publicKey2"])
        }

        // R7-A1: when deleting the scoped key succeeds and deleting legacy `recipient` fails,
        // retirement retry must still require `recipient` deletion before importing format 2.
        try withStore { store, _, _ in
            let wire = Wire()
            let receiver = wire.receiver(store)
            try wire.hold("phone", 1, seed: "initial", favourite: true)
            receiver.feed(.scene(active: true))
            receiver.feed(.launch)
            try wire.hold("phone", 2, seed: "hybrid", favourite: false, format: .two)
            wire.items.items["recipient"] = Curve25519.KeyAgreement.PrivateKey().rawRepresentation
            wire.items.defaults.set(wire.installation, forKey: WatchKey.marker)
            wire.items.refuse = "delete recipient"
            receiver.feed(.context)
            XCTAssertNil(wire.items.items["recipient.\(wire.installation)"])
            XCTAssertNotNil(wire.items.items["recipient"])
            XCTAssertEqual(try installedValues(store)["seed"] as? String, "initial")
            try XCTUnwrap(wire.timers.popLast())()
            XCTAssertNotNil(wire.items.items["recipient"])
            XCTAssertTrue(receiver.state.held)
            XCTAssertEqual(try installedValues(store)["seed"] as? String, "initial", "must not import while legacy key remains")
            wire.items.refuse = nil
            try XCTUnwrap(wire.timers.popLast())()
            XCTAssertNil(wire.items.items["recipient"])
            XCTAssertEqual(try installedValues(store)["seed"] as? String, "hybrid")
        }
    }

    func testFailedMarkerWriteStillBlocksFormatOneAndRecovers() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        func withUpgraded(_ body: (WatchStore, Data, Wire, WatchReceiver, URL) throws -> Void) throws {
            try withStore { store, plan, _ in
                let wire = Wire()
                let receiver = wire.receiver(store)
                try wire.hold("phone", 1, seed: "initial", favourite: true)
                receiver.feed(.scene(active: true))
                receiver.feed(.launch)
                let dir = wire.items.markerURL.deletingLastPathComponent()
                defer { try? FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: dir.path) }
                try body(store, plan, wire, receiver, dir)
            }
        }
        func lockDir(_ dir: URL) { try? FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: dir.path) }
        func unlockDir(_ dir: URL) throws { try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: dir.path) }

        // Case 1: staging succeeds, then marker directory becomes unwritable while Keychain is writable.
        // Deleting K1 durably blocks format 1, format-2 imports, and retry finishes the marker write.
        try withUpgraded { store, plan, wire, receiver, dir in
            XCTAssertEqual(try installedValues(store)["seed"] as? String, "initial")
            wire.items.afterStage = { lockDir(dir) }
            try wire.hold("phone", 2, seed: "hybrid", favourite: false, format: .two)
            receiver.feed(.context)
            wire.items.afterStage = {}
            XCTAssertNil(wire.items.items["recipient.\(wire.installation)"], "marker failure must still attempt K1 deletion")
            XCTAssertNil(try wire.items.read()?.key)
            XCTAssertTrue(receiver.state.keyOwed)

            try wire.hold("phone", 3, seed: "downgraded", favourite: true)
            let classic = try XCTUnwrap(wire.retained)
            let freshStore = WatchStore(app: store.app, policy: store.policy, plan: plan, grants: store.grants)
            XCTAssertEqual(try freshStore.receive(classic, read: wire.items.readCandidates, stage: { try wire.items.files.writeStaged($0) }, retire: { _ in XCTFail("format 1 retired"); return .complete }).0, .settled)
            XCTAssertEqual(try installedValues(store)["seed"] as? String, "hybrid")

            try unlockDir(dir)
            try XCTUnwrap(wire.timers.popLast())()
            XCTAssertFalse(receiver.state.keyOwed)
            XCTAssertFalse(FileManager.default.fileExists(atPath: wire.items.stagedURL.path))
            XCTAssertEqual(Set(try XCTUnwrap(wire.contexts.last).keys), ["installation", "publicKey2"])
        }

        // Case 2 (R6-A1): staging succeeds, then BOTH marker write and Keychain deletion fail,
        // and the process exits before retry succeeds. A fresh WatchStore and receiver on relaunch
        // still refuse superseding format-1 revision 3 and complete retirement on recovery.
        try withUpgraded { store, plan, wire, receiver, dir in
            wire.items.afterStage = { lockDir(dir) }
            wire.items.refuse = "delete recipient.\(wire.installation)"
            try wire.hold("phone", 2, seed: "hybrid", favourite: false, format: .two)
            let hybrid = try XCTUnwrap(wire.retained)
            receiver.feed(.context)
            wire.items.afterStage = {}
            XCTAssertTrue(receiver.state.held)
            XCTAssertTrue(receiver.state.keyOwed)
            XCTAssertEqual(try installedValues(store)["seed"] as? String, "initial")
            XCTAssertEqual(wire.contexts.count, 1, "failed retirement must not republish publicKey")

            // Process exits; WCSession now holds superseding format-1 revision 3.
            try wire.hold("phone", 3, seed: "downgraded", favourite: true)
            let relaunchedStore = WatchStore(app: store.app, policy: store.policy, plan: plan, grants: store.grants)
            let relaunched = wire.receiver(relaunchedStore)
            relaunched.feed(.scene(active: true))
            relaunched.feed(.launch)
            XCTAssertEqual(try installedValues(relaunchedStore)["seed"] as? String, "initial")
            XCTAssertEqual(wire.contexts.count, 1, "relaunch must not republish publicKey while retirement is incomplete")
            XCTAssertTrue(relaunched.state.keyOwed)
            XCTAssertNil(try wire.items.read()?.key)

            try unlockDir(dir)
            wire.items.refuse = nil
            try XCTUnwrap(wire.timers.popLast())()
            XCTAssertFalse(relaunched.state.keyOwed)
            XCTAssertNil(wire.items.items["recipient.\(wire.installation)"])
            XCTAssertFalse(FileManager.default.fileExists(atPath: wire.items.stagedURL.path))
            XCTAssertNil(try wire.items.read()?.key)
            XCTAssertEqual(Set(try XCTUnwrap(wire.contexts.last).keys), ["installation", "publicKey2"])

            wire.retained = hybrid
            relaunched.feed(.context)
            XCTAssertEqual(try installedValues(relaunchedStore)["seed"] as? String, "hybrid")
        }

        // A staging failure still attempts retirement, blocking format 1 while leaving import and marker owed.
        try withUpgraded { store, _, wire, receiver, dir in
            lockDir(dir)
            try wire.hold("phone", 2, seed: "hybrid", favourite: false, format: .two)
            receiver.feed(.context)
            XCTAssertTrue(receiver.state.held)
            XCTAssertNil(try wire.items.read()?.key, "a staging failure still attempts K1 deletion to block format 1")
            try unlockDir(dir)
            try XCTUnwrap(wire.timers.popLast())()
            XCTAssertEqual(try installedValues(store)["seed"] as? String, "hybrid")
            XCTAssertNil(try wire.items.read()?.key)
        }

        // A rejected envelope cannot become retirement evidence if the X-Wing key disappears.
        try withUpgraded { store, _, wire, receiver, dir in
            try wire.hold("phone", 2, seed: "hybrid", favourite: false, format: .two)
            var tampered = try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(wire.retained)) as? [String: Any])
            tampered["revision"] = 3
            wire.retained = try JSONSerialization.data(withJSONObject: tampered)
            wire.items.afterStage = { lockDir(dir) }
            receiver.feed(.context)
            wire.items.afterStage = {}
            XCTAssertFalse(receiver.state.held)
            XCTAssertFalse(receiver.state.keyOwed)
            XCTAssertFalse(FileManager.default.fileExists(atPath: wire.items.stagedURL.path))
            wire.items.items.removeValue(forKey: "recipient2.\(wire.installation)")
            try wire.hold("phone", 2, seed: "after-tamper", favourite: false)
            let relaunched = wire.receiver(store)
            relaunched.feed(.launch)
            XCTAssertEqual(try installedValues(store)["seed"] as? String, "after-tamper")
            XCTAssertEqual(try wire.items.read()?.installation, wire.installation)
        }
    }

    func testRetirementFailuresAndSupersededImport() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        try withStore { store, _, root in
            let wire = Wire()
            let receiver = wire.receiver(store)
            try wire.hold("phone", 1, seed: "account A", favourite: true)
            receiver.feed(.scene(active: true))
            receiver.feed(.launch)
            XCTAssertEqual(try installedValues(store)["seed"] as? String, "account A")
            try wire.hold("phone", 2, seed: "account B", favourite: false, format: .two)
            let hybrid = try XCTUnwrap(wire.retained)
            var tampered = try XCTUnwrap(JSONSerialization.jsonObject(with: hybrid) as? [String: Any])
            tampered["revision"] = 3
            wire.items.trace = []
            wire.retained = try JSONSerialization.data(withJSONObject: tampered)
            receiver.feed(.context)
            XCTAssertEqual(wire.items.trace, ["read recipient.\(wire.installation)", "read recipient2.\(wire.installation)", "read recipient"])
            XCTAssertFalse(receiver.state.held)
            XCTAssertEqual(wire.contexts.count, 1)
            try wire.hold("phone", 1, seed: "account A", favourite: true)
            let legacy = try XCTUnwrap(wire.retained)
            XCTAssertNoThrow(try wire.items.read()?.decrypt(JSONDecoder().decode(WatchEnvelope.self, from: legacy)))

            wire.retained = hybrid
            wire.items.trace = []
            wire.items.refuse = "read recipient.\(wire.installation)"
            receiver.feed(.context)
            XCTAssertTrue(receiver.state.held)
            XCTAssertEqual(wire.items.trace, ["read recipient.\(wire.installation)"])

            wire.items.refuse = "delete recipient.\(wire.installation)"
            receiver.feed(.context)
            XCTAssertTrue(receiver.state.held)
            XCTAssertTrue(receiver.state.keyOwed)
            XCTAssertTrue(store.ready())
            XCTAssertNil(try wire.items.read()?.key)
            XCTAssertNotNil(wire.items.items["recipient.\(wire.installation)"])
            XCTAssertEqual(wire.contexts.count, 1)
            XCTAssertEqual(wire.timers.count, 1)

            let secret = root.appendingPathComponent("Library/Caches/exact/\(store.app)/agent/sealed/secrets/seed")
            let saved = root.appendingPathComponent("saved-seed")
            try FileManager.default.moveItem(at: secret, to: saved)
            try FileManager.default.createDirectory(at: secret, withIntermediateDirectories: false)
            wire.items.refuse = nil
            wire.publications = [false]
            try XCTUnwrap(wire.timers.popLast())()
            XCTAssertFalse(store.ready(), "the import left its journal")
            XCTAssertNil(try wire.items.read()?.key)
            XCTAssertTrue(receiver.state.keyOwed)
            XCTAssertEqual(Set(try XCTUnwrap(wire.contexts.last).keys), ["installation", "publicKey2"])

            wire.retained = legacy
            let restarted = wire.receiver(store)
            restarted.feed(.launch)
            XCTAssertFalse(restarted.state.held)
            XCTAssertFalse(store.ready(), "a context that cannot open leaves the journal")
            XCTAssertThrowsError(try XCTUnwrap(wire.items.read()).decrypt(JSONDecoder().decode(WatchEnvelope.self, from: legacy)))
            try FileManager.default.removeItem(at: secret)
            try FileManager.default.moveItem(at: saved, to: secret)
            wire.retained = hybrid
            restarted.feed(.context)
            XCTAssertTrue(store.ready())
            XCTAssertEqual(try installedValues(store)["seed"] as? String, "account B")
        }
    }

    func testAStaleOrInvalidOpenStillRetiresFormatOne() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        try withStore { store, _, _ in
            for (revision, value) in [(1, "false"), (3, "invalid boolean")] {
                let wire = Wire()
                let receiver = wire.receiver(store)
                try wire.hold("phone", 2, favourite: true)
                receiver.feed(.launch)
                let snapshot: [String: Any] = ["sender": "phone", "revision": revision,
                    "values": ["seed": "fixture", "exact.state.favourite": value]]
                let publicKey = try XCTUnwrap(wire.items.read()?.publicKey2)
                wire.retained = try WatchEnvelope.wireData(WatchEnvelope.seal(snapshot: snapshot, recipient: wire.installation, format: .two, publicKey: publicKey))
                receiver.feed(.context)
                XCTAssertTrue(store.ready())
                XCTAssertFalse(receiver.state.held)
                XCTAssertNil(try wire.items.read()?.key)
                XCTAssertEqual(Set(try XCTUnwrap(wire.contexts.last).keys), ["installation", "publicKey2"])
            }
        }
    }

    func testTheFloorSurvivesAStrippedAnnouncementAndARestart() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        try withStore { store, plan, root in
            let wire = Wire(installation: UUID().uuidString)
            var offer = try wire.items.load().context()
            let hybrid = try XCTUnwrap(WatchPeer(offer))
            offer.removeValue(forKey: "publicKey2")
            let classic = try XCTUnwrap(WatchPeer(offer))
            let different = try XCTUnwrap(WatchPeer(["installation": UUID().uuidString, "publicKey": offer["publicKey"]!]))
            let restarted = { WatchStore(app: store.app, policy: store.policy, plan: plan, grants: store.grants) }
            let floor = root.appendingPathComponent("Library/Caches/exact/\(store.app)/agent/sealed/kv/exact.watch/mzwg633s")
            var formats: [Int] = []
            let hand: ([String: Any]) throws -> Void = { context in
                XCTAssertEqual(Set(context.keys), ["snapshot"])
                XCTAssertLessThanOrEqual(try PropertyListSerialization.data(fromPropertyList: context, format: .binary, options: 0).count, WatchEnvelope.limit)
                let envelope = try JSONDecoder().decode(WatchEnvelope.self, from: XCTUnwrap(context["snapshot"] as? Data))
                formats.append(envelope.format)
            }

            // Delivery had the hybrid offer, but the latest dictionary has already been superseded.
            try FileManager.default.createDirectory(at: floor, withIntermediateDirectories: true)
            store.observe(hybrid)
            XCTAssertEqual(store.submit(sender: "phone", peer: classic, hand: hand).result, "failed")
            XCTAssertTrue(formats.isEmpty)
            try FileManager.default.removeItem(at: floor)
            XCTAssertEqual(store.submit(sender: "phone", peer: classic, hand: hand).result, "noWatch")
            XCTAssertEqual(restarted().submit(sender: "phone", peer: classic, hand: hand).result, "noWatch")
            XCTAssertTrue(formats.isEmpty)

            try FileManager.default.removeItem(at: floor)
            store.observe(hybrid)
            XCTAssertEqual(restarted().submit(sender: "phone", peer: classic, hand: hand).result, "noWatch")
            XCTAssertEqual(restarted().submit(sender: "phone", peer: hybrid, suite: false, hand: hand).result, "noWatch")
            XCTAssertEqual(store.submit(sender: "phone", peer: different, suite: false, hand: hand).result, "accepted")
            var onlyHybrid = try wire.items.load().context()
            onlyHybrid.removeValue(forKey: "publicKey")
            let hybridOnly = try XCTUnwrap(WatchPeer(onlyHybrid))
            XCTAssertEqual(store.submit(sender: "phone", peer: hybridOnly, suite: false, hand: hand).result, "noWatch")
            XCTAssertEqual(store.submit(sender: "phone", peer: hybrid, hand: hand).result, "accepted")

            for _ in 0..<32 {
                onlyHybrid["installation"] = UUID().uuidString
                store.observe(try XCTUnwrap(WatchPeer(onlyHybrid)))
            }
            XCTAssertEqual(try String(contentsOf: floor, encoding: .utf8), #""all""#)
            XCTAssertEqual(store.submit(sender: "phone", peer: classic, hand: hand).result, "noWatch")
            XCTAssertEqual(store.submit(sender: "phone", peer: different, hand: hand).result, "noWatch")
            XCTAssertEqual(store.submit(sender: "phone", peer: try XCTUnwrap(WatchPeer(onlyHybrid)), hand: hand).result, "accepted")
            XCTAssertEqual(formats, [1, 2, 2])
        }
    }

    func testFailedFloorWritesRememberEveryObservedInstallation() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        try withStore { store, plan, root in
            let wire = Wire(installation: UUID().uuidString)
            var offer = try wire.items.load().context()
            let legacyKey = try XCTUnwrap(offer["publicKey"])
            let floor = root.appendingPathComponent("Library/Caches/exact/\(store.app)/agent/sealed/kv/exact.watch/mzwg633s")
            let hand: ([String: Any]) throws -> Void = { _ in XCTFail("a format-1 snapshot left the phone") }
            func denyWrites() throws {
                try FileManager.default.createDirectory(at: floor, withIntermediateDirectories: true)
            }
            func legacy(_ id: String) throws -> WatchPeer {
                try XCTUnwrap(WatchPeer(["installation": id, "publicKey": legacyKey]))
            }
            let first = wire.installation
            let second = UUID().uuidString
            try denyWrites()
            store.observe(try XCTUnwrap(WatchPeer(offer)))
            offer["installation"] = second
            store.observe(try XCTUnwrap(WatchPeer(offer)))
            try FileManager.default.removeItem(at: floor)
            let unaffected = try legacy(UUID().uuidString)
            XCTAssertEqual(store.submit(sender: "phone", peer: unaffected) { context in
                let envelope = try JSONDecoder().decode(WatchEnvelope.self, from: XCTUnwrap(context["snapshot"] as? Data))
                XCTAssertEqual(envelope.format, WatchEnvelope.Format.one.rawValue)
            }.result, "accepted")
            for id in [first, second] {
                XCTAssertEqual(store.submit(sender: "phone", peer: try legacy(id), hand: hand).result, "noWatch")
            }

            try FileManager.default.removeItem(at: floor)
            try denyWrites()
            for _ in 0..<33 {
                offer["installation"] = UUID().uuidString
                store.observe(try XCTUnwrap(WatchPeer(offer)))
            }
            let different = try legacy(UUID().uuidString)
            XCTAssertEqual(store.submit(sender: "phone", peer: different, hand: hand).result, "failed")
            try FileManager.default.removeItem(at: floor)
            XCTAssertEqual(store.submit(sender: "phone", peer: different, hand: hand).result, "noWatch")
            XCTAssertEqual(try String(contentsOf: floor, encoding: .utf8), #""all""#)
            let restarted = WatchStore(app: store.app, policy: store.policy, plan: plan, grants: store.grants)
            XCTAssertEqual(restarted.submit(sender: "phone", peer: different, hand: hand).result, "noWatch")
        }
    }

    func testTheLimitCountsFormat2sLargerKey() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        try withStore { store, _, _ in
            let wire = Wire(installation: UUID().uuidString)
            let hybrid = try XCTUnwrap(WatchPeer(wire.items.load().context()))
            let classic = try XCTUnwrap(WatchPeer(["installation": wire.installation, "publicKey": wire.key.publicKey.rawRepresentation]))
            let otherClassic = try XCTUnwrap(WatchPeer(["installation": UUID().uuidString, "publicKey": wire.key.publicKey.rawRepresentation]))
            func stored(_ revision: Int, bytes: Int) throws {
                _ = try store.request("apply", fields: ["snapshot": ["sender": "other", "revision": revision,
                    "values": ["seed": String(repeating: "s", count: bytes)]]])
            }
            var handed: [WatchEnvelope] = []
            let hand: ([String: Any]) throws -> Void = { context in
                XCTAssertEqual(Set(context.keys), ["snapshot"])
                XCTAssertLessThanOrEqual(try PropertyListSerialization.data(fromPropertyList: context, format: .binary, options: 0).count, WatchEnvelope.limit)
                handed.append(try JSONDecoder().decode(WatchEnvelope.self, from: XCTUnwrap(context["snapshot"] as? Data)))
            }
            try stored(1, bytes: 43_800)
            XCTAssertEqual(store.submit(sender: "phone", peer: hybrid, hand: hand).result, "oversized")
            XCTAssertEqual(store.submit(sender: "phone", peer: classic, hand: hand).result, "noWatch")
            XCTAssertTrue(handed.isEmpty)
            XCTAssertEqual(store.submit(sender: "phone", peer: otherClassic, hand: hand).result, "accepted")
            // R6-A2: a 43,300-byte secret fits in both format 1 (main) and format 2 (~59,516-byte plist)
            // when the outer envelope does not escape base64 slashes.
            try stored(2, bytes: 43_300)
            XCTAssertEqual(store.submit(sender: "phone", peer: hybrid, hand: hand).result, "accepted")
            let opened = try XCTUnwrap(wire.items.read()).decrypt(XCTUnwrap(handed.last))
            XCTAssertEqual(try XCTUnwrap((try XCTUnwrap(handed.last).snapshot(opened)["values"] as? [String: Any])?["seed"] as? String).count, 43_300)
            XCTAssertEqual(handed.map(\.revision), [1, 2])
            XCTAssertEqual(handed.map(\.format), [1, 2])

            func fixture(ciphertextBytes: Int) throws -> Data {
                try WatchEnvelope.wireData(WatchEnvelope(format: 2, recipient: wire.installation, sender: "phone",
                    revision: 1, state: [:], names: ["seed"], encapsulated: Data(count: 1_120), ciphertext: Data(count: ciphertextBytes)))
            }
            let room = try WatchEnvelope.limit - 1 - fixture(ciphertextBytes: 0).count
            let envelope = try fixture(ciphertextBytes: (room / 4) * 3)
            XCTAssertLessThan(envelope.count, WatchEnvelope.limit)
            XCTAssertThrowsError(try WatchStore.context(for: envelope)) {
                guard case WatchEnvelope.Failure.oversized = $0 else { return XCTFail("unexpected refusal: \($0)") }
            }
        }
    }

    /// `WatchSender` performs what `WatchSend` decides: twenty changes before the
    /// queued send's turn are one submit, a failure is retried, a refusal reported.
    func testTheSenderSubmitsOncePerQueuedSend() {
        var observers = 0, queued: [() -> Void] = [], timers: [() -> Void] = [], reports: [WatchSend.Refusal] = []
        var answers: [WatchSend.Submitted] = [.accepted, .failed, .accepted, .refused(.oversized)], submits = 0
        let sender = WatchSender(ports: .init(
            observeForeground: { observers += 1 }, activate: { .activated }, enqueue: { queued.append($0) },
            submit: { submits += 1; return answers.removeFirst() }, report: { reports.append($0) },
            schedule: { _, work in timers.append(work) }))
        /// The oldest waiting work's turn, if any waits.
        func turn(_ waiting: inout [() -> Void]) { if !waiting.isEmpty { waiting.removeFirst()() } }
        for _ in 0..<20 { sender.feed(.changed) }
        XCTAssertEqual(queued.count, 1)
        turn(&queued)
        XCTAssertEqual(submits, 1)
        sender.feed(.changed)
        turn(&queued)
        XCTAssertEqual(submits, 2, "a later change still sends")
        XCTAssertEqual(timers.count, 1, "the failed send has no retry")
        turn(&timers)
        turn(&queued)
        XCTAssertEqual(submits, 3)
        sender.feed(.changed)
        turn(&queued)
        XCTAssertEqual(reports, [.oversized])
        XCTAssertEqual(observers, 1)
        XCTAssertTrue(queued.isEmpty && timers.isEmpty)
    }

    func testJSONRevisionMustBeAPositiveInteger() throws {
        let key = Curve25519.KeyAgreement.PrivateKey()
        for revision in ["0", "-1", "1.5", "true", "18446744073709551616"] {
            let data = Data("{\"sender\":\"phone\",\"revision\":\(revision),\"values\":{}}".utf8)
            let snapshot = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
            XCTAssertThrowsError(try WatchEnvelope.seal(snapshot: snapshot, recipient: "watch", publicKey: key.publicKey.rawRepresentation), revision)
        }
    }

    func testNodeDrawsReplicateOnlyOncePerGeneration() throws {
        let app = ExactApp.shared
        let previous = app.replicateStore
        defer { app.replicateStore = previous }
        var sends = 0
        app.replicateStore = { sends += 1 }
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let session = app.makeSession(label: "watch-send")
        session.boot(size: CGSize(width: 200, height: 200))
        defer { session.destroy() }
        for _ in 0..<20 { session.firstDrawn(generation: session.generation, token: 0) }
        XCTAssertEqual(sends, 1)
    }

    func testRetainedContextHasCiphertextAndAuthenticatesStateAndRevision() throws {
        let key = Curve25519.KeyAgreement.PrivateKey()
        let snapshot: [String: Any] = ["sender": "phone", "revision": UInt64(8),
            "values": ["seed": "synthetic-secret-only", "exact.state.liked": "true", "deleted": NSNull()]]
        let envelope = try WatchEnvelope.seal(snapshot: snapshot, recipient: "watch", publicKey: key.publicKey.rawRepresentation)
        let bytes = try WatchEnvelope.wireData(envelope)
        XCTAssertFalse(String(decoding: bytes, as: UTF8.self).contains("synthetic-secret-only"))
        let result = try envelope.open(recipient: "watch", key: key)
        let values = try XCTUnwrap(result["values"] as? [String: Any])
        XCTAssertEqual(values["seed"] as? String, "synthetic-secret-only")
        XCTAssertTrue(values["deleted"] is NSNull)
        XCTAssertEqual(values["exact.state.liked"] as? String, "true")
        var wire = try XCTUnwrap(JSONSerialization.jsonObject(with: bytes) as? [String: Any])
        wire["revision"] = 9
        let changed = try JSONDecoder().decode(WatchEnvelope.self, from: JSONSerialization.data(withJSONObject: wire))
        XCTAssertThrowsError(try changed.open(recipient: "watch", key: key))
        wire["revision"] = 8; wire["state"] = ["exact.state.liked": "false"]
        let state = try JSONDecoder().decode(WatchEnvelope.self, from: JSONSerialization.data(withJSONObject: wire))
        XCTAssertThrowsError(try state.open(recipient: "watch", key: key))
    }
    func testReplacementWatchAndSkippedRevisions() throws {
        let key = Curve25519.KeyAgreement.PrivateKey(), replacement = Curve25519.KeyAgreement.PrivateKey()
        for revision in [UInt64(1), 10, 100] {
            let envelope = try WatchEnvelope.seal(snapshot: ["sender": "phone", "revision": revision, "values": ["seed": "fixture"]], recipient: "first", publicKey: key.publicKey.rawRepresentation)
            XCTAssertNoThrow(try envelope.open(recipient: "first", key: key))
            XCTAssertThrowsError(try envelope.open(recipient: "second", key: key))
            XCTAssertThrowsError(try envelope.open(recipient: "first", key: replacement))
        }
    }
}

private enum Frozen1 {
    static let header = Data(#"{"format":1,"names":["seed"],"recipient":"watch","revision":1,"sender":"phone","state":{}}"#.utf8)
    static let info = Data("Exact watch sync v1".utf8)

    static func open(_ data: Data, key: Curve25519.KeyAgreement.PrivateKey, expectedHeader: Data? = nil) throws -> Data {
        let wire = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertEqual(Set(wire.keys), ["format", "names", "recipient", "revision", "sender", "state", "encapsulated", "ciphertext"])
        let encapsulated = try XCTUnwrap(Data(base64Encoded: XCTUnwrap(wire["encapsulated"] as? String)))
        let ciphertext = try XCTUnwrap(Data(base64Encoded: XCTUnwrap(wire["ciphertext"] as? String)))
        var fields = wire
        fields.removeValue(forKey: "encapsulated")
        fields.removeValue(forKey: "ciphertext")
        let authenticated = try JSONSerialization.data(withJSONObject: fields, options: [.sortedKeys])
        if let expectedHeader { XCTAssertEqual(authenticated, expectedHeader) }
        XCTAssertEqual(fields["format"] as? Int, 1)
        var reader = try HPKE.Recipient(privateKey: key, ciphersuite: .Curve25519_SHA256_ChachaPoly,
                                        info: info, encapsulatedKey: encapsulated)
        return try reader.open(ciphertext, authenticating: authenticated)
    }

    static func seal(recipient: String, revision: Int, publicKey: Data, favourite: Bool) throws -> Data {
        var fields: [String: Any] = ["format": 1, "names": ["seed"], "recipient": recipient,
            "revision": revision, "sender": "phone", "state": ["exact.state.favourite": "\(favourite)"]]
        let header = try JSONSerialization.data(withJSONObject: fields, options: [.sortedKeys])
        let key = try Curve25519.KeyAgreement.PublicKey(rawRepresentation: publicKey)
        var sealer = try HPKE.Sender(recipientKey: key, ciphersuite: .Curve25519_SHA256_ChachaPoly, info: info)
        fields["encapsulated"] = sealer.encapsulatedKey.base64EncodedString()
        fields["ciphertext"] = try sealer.seal(Data(#"{"seed":"fixture"}"#.utf8), authenticating: header).base64EncodedString()
        return try JSONSerialization.data(withJSONObject: fields)
    }
}
