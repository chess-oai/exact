// Regression tests for the three X-Wing change-over rollback sequences (#3043):
// (1) stage write failure still writes the retirement marker and deletes the format-1 key,
// (2) Curve25519 key loss stays distinct from authenticated retirement across publish + rollback,
// (3) first upgrade with stale UserDefaults checks a retained format-1 snapshot before picking an ID.
import CryptoKit
import Foundation
import XCTest
import ExactCore
@testable import ExactWatchSync
@testable import ExactKit

final class WatchSyncRollbackTests: XCTestCase {
    private enum StageFailure: Error { case denied }

    private func withStore(_ body: (WatchStore, Data, URL) throws -> Void) throws {
        let plan = try fixturePlan("WATCH_SYNC")
        let receipt = try XCTUnwrap(try JSONSerialization.jsonObject(with: Runtime.bakedCompat()) as? [String: Any])
        let app = try XCTUnwrap((receipt["inputs"] as? [String: Any])?["app"] as? String)
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_WATCH_SYNC_PLAN"])
        let root = URL(fileURLWithPath: path).deletingLastPathComponent().appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let variables = ["HOME": root.path, "EXACT_APP_GROUP_ROOT": root.path, "EXACT_APP_GROUP_APP": app,
                         "EXACT_AGENT": "1", "EXACT_AGENT_STORAGE": "sealed", "EXACT_STORE": "memory"]
        let saved = variables.keys.map { ($0, getenv($0).map { String(cString: $0) }) }
        for (key, value) in variables { setenv(key, value, 1) }
        defer {
            for (key, value) in saved { if let value { setenv(key, value, 1) } else { unsetenv(key) } }
            try? FileManager.default.removeItem(at: root)
        }
        try body(WatchStore(app: app, policy: ["state": ["favourite"], "secrets": ["seed"]], plan: plan, grants: "secret.keep seed"), plan, root)
    }

    private func installedValues(_ store: WatchStore) throws -> [String: Any] {
        let key = Curve25519.KeyAgreement.PrivateKey()
        let envelope = try store.request("snapshot", fields: ["sender": "fixture", "recipient": "fixture",
            "publicKey": key.publicKey.rawRepresentation.base64EncodedString()])
        let bytes = try JSONSerialization.data(withJSONObject: envelope)
        let sealed = try JSONDecoder().decode(WatchEnvelope.self, from: bytes)
        let clear = try sealed.decrypt(recipient: "fixture", key: key, seed: nil)
        return try XCTUnwrap(try sealed.snapshot(clear)["values"] as? [String: Any])
    }

    private func sealFormat1(recipient: String, sender: String = "phone", revision: Int, publicKey: Data, seed: String, favourite: Bool) throws -> Data {
        let snapshot: [String: Any] = ["sender": sender, "revision": revision,
                                       "values": ["seed": seed, "exact.state.favourite": "\(favourite)"]]
        return try WatchEnvelope.wireData(WatchEnvelope.seal(snapshot: snapshot, recipient: recipient, format: .one, publicKey: publicKey))
    }

    private func sealFormat2(recipient: String, sender: String = "phone", revision: Int, publicKey2: Data, seed: String, favourite: Bool) throws -> Data {
        let snapshot: [String: Any] = ["sender": sender, "revision": revision,
                                       "values": ["seed": seed, "exact.state.favourite": "\(favourite)"]]
        return try WatchEnvelope.wireData(WatchEnvelope.seal(snapshot: snapshot, recipient: recipient, format: .two, publicKey: publicKey2))
    }

    private final class KeyHarness {
        var items: [String: Data] = [:]
        var refuseDelete: String?
        var failWriteMarker = false
        var failStage = false
        let domain = "watch-sync-rollback." + UUID().uuidString
        lazy var defaults = UserDefaults(suiteName: domain)!
        lazy var markerURL = FileManager.default.temporaryDirectory.appendingPathComponent(domain).appendingPathComponent("marker")
        deinit {
            defaults.removePersistentDomain(forName: domain)
            try? FileManager.default.removeItem(at: markerURL.deletingLastPathComponent())
        }

        var files: WatchFiles {
            let local = WatchFiles.local(markerURL: markerURL)
            return WatchFiles(
                readMarker: local.readMarker,
                writeMarker: { data in
                    if self.failWriteMarker { throw WatchEnvelope.Failure.unavailable }
                    try local.writeMarker(data)
                },
                readStaged: local.readStaged,
                writeStaged: { data in
                    if self.failStage { throw StageFailure.denied }
                    try local.writeStaged(data)
                },
                deleteStaged: local.deleteStaged)
        }

        var keys: WatchKeychain {
            WatchKeychain(
                read: { self.items[$0] },
                add: { account, bytes in
                    XCTAssertNil(self.items.updateValue(bytes, forKey: account))
                },
                rename: { old, scoped in
                    let bytes = try XCTUnwrap(self.items.removeValue(forKey: old))
                    XCTAssertNil(self.items.updateValue(bytes, forKey: scoped))
                },
                delete: { account in
                    if let refuse = self.refuseDelete, refuse == (account ?? "service") {
                        throw WatchEnvelope.Failure.keychain
                    }
                    if let account { self.items.removeValue(forKey: account) } else { self.items.removeAll() }
                },
                deleteScoped: {
                    self.items = self.items.filter { $0.key == WatchKey.legacy }
                })
        }

        func load(reconcilePending: Bool = false, retained: () -> WatchEnvelope? = { nil }) throws -> (key: WatchKey, deferred: Bool) {
            try WatchKey.load(defaults: defaults, keys: keys, files: files, reconcilePending: reconcilePending, retained: retained)
        }

        func readCandidates(_ envelope: WatchEnvelope) throws -> WatchKey.ReceiveState {
            try WatchKey.readCandidates(defaults: defaults, keys: keys, files: files, envelope: envelope)
        }

        func retire(_ key: WatchKey) -> WatchKey.Retirement {
            key.retire(in: keys, files: files, defaults: defaults)
        }

        func readMarker() throws -> WatchKey.Marker? {
            try files.readMarker().map(WatchKey.decodeMarker)
        }
    }

    /// Sequence (1): Authenticating format-2 revision 2 when staging fails must still record the
    /// retirement marker and delete the format-1 key, refusing format-1 revision 3 before retry.
    func testStageFailureStillRetiresFormat1AndBlocksLaterFormat1Revision() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }

        enum RetireFault { case none, deletionFails, markerFails }
        for fault in [RetireFault.none, .deletionFails, .markerFails] {
            try withStore { store, _, _ in
                let harness = KeyHarness()
                let initial = try harness.load().key
                let id = initial.installation
                let pub1 = try XCTUnwrap(initial.key?.publicKey.rawRepresentation)
                let pub2 = try XCTUnwrap(initial.publicKey2)

                // Revision 1 arrives on format 1 before the change-over.
                let f1Rev1 = try sealFormat1(recipient: id, revision: 1, publicKey: pub1, seed: "v1", favourite: true)
                let r1 = try store.receive(f1Rev1, read: harness.readCandidates, stage: harness.files.writeStaged, retire: harness.retire)
                XCTAssertEqual(r1.0, .applied)
                XCTAssertEqual(try installedValues(store)["seed"] as? String, "v1")

                // Revision 2 arrives on format 2 while staging fails.
                let f2Rev2 = try sealFormat2(recipient: id, revision: 2, publicKey2: pub2, seed: "v2-hybrid", favourite: false)
                harness.failStage = true
                if fault == .deletionFails { harness.refuseDelete = "recipient.\(id)" }
                if fault == .markerFails { harness.failWriteMarker = true }

                let r2 = try store.receive(f2Rev2, read: harness.readCandidates, stage: harness.files.writeStaged, retire: harness.retire)
                XCTAssertTrue(r2.retired, "\(fault): retirement must be reported even when staging failed")
                switch fault {
                case .none:
                    XCTAssertEqual(r2.0, .applied, "when marker write and key deletion both succeed, format 2 imports")
                    XCTAssertEqual(try harness.readMarker()?.retired, true)
                    XCTAssertNil(harness.items["recipient.\(id)"])
                case .deletionFails:
                    XCTAssertEqual(r2.0, .failed, "key deletion still gates format-2 import")
                    XCTAssertEqual(try harness.readMarker()?.retired, true, "marker must still record retirement despite stage failure")
                case .markerFails:
                    XCTAssertEqual(r2.0, .failed, "without a durable marker or stage file, format-2 import waits for retry")
                    XCTAssertNil(harness.items["recipient.\(id)"], "format-1 key must already be deleted from Keychain")
                }

                // Format-1 revision 3 from the same sender arrives before the retry and MUST be refused.
                let f1Rev3 = try sealFormat1(recipient: id, revision: 3, publicKey: pub1, seed: "v3-rollback", favourite: true)
                let r3 = try store.receive(f1Rev3, read: harness.readCandidates, stage: harness.files.writeStaged, retire: harness.retire)
                XCTAssertEqual(r3.0, .settled, "\(fault): format-1 rev 3 must not open after authenticated format-2 rev 2")
                XCTAssertNotEqual(try installedValues(store)["seed"] as? String, "v3-rollback")

                // Clearing the transient faults allows format-2 revision 2 to finish cleanly if it had not yet imported.
                harness.failStage = false
                harness.refuseDelete = nil
                harness.failWriteMarker = false
                if fault != .none {
                    let retry = try store.receive(f2Rev2, read: harness.readCandidates, stage: harness.files.writeStaged, retire: harness.retire)
                    XCTAssertEqual(retry.0, .applied)
                    XCTAssertEqual(try harness.readMarker()?.retired, true)
                    XCTAssertNil(harness.items["recipient.\(id)"])
                    XCTAssertEqual(try installedValues(store)["seed"] as? String, "v2-hybrid")
                }
            }
        }
    }

    /// Sequence (2): Losing Curve25519 without ever authenticating format 2 must stay distinct from
    /// authenticated retirement across publication, an older watch binary's rollback installation,
    /// and re-upgrade.
    func testKeyLossWithoutFormat2AuthenticationPreservesSubsequentRollbackInstallation() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        try withStore { store, _, _ in
            let harness = KeyHarness()
            let initial = try harness.load().key
            let initialId = initial.installation
            XCTAssertEqual(try harness.readMarker()?.retired, false)

            // Installation loses its Curve25519 key without ever opening format 2, then publishes once.
            harness.items.removeValue(forKey: "recipient.\(initialId)")
            let publishedAfterLoss = try harness.load(reconcilePending: false).key
            XCTAssertEqual(publishedAfterLoss.installation, initialId)
            XCTAssertNil(publishedAfterLoss.key, "publishes X-Wing alone while Curve25519 is missing")
            XCTAssertNotNil(publishedAfterLoss.seed)
            let markerAfterLoss = try XCTUnwrap(try harness.readMarker())
            XCTAssertFalse(markerAfterLoss.retired, "key loss must not write an authenticated retirement marker")
            XCTAssertFalse(markerAfterLoss.history.contains(initialId), "key loss must not record installation in retired history")

            // An older watch binary rolls back, creates a new installation B with unscoped `recipient`,
            // and the phone seals a retained format-1 snapshot to B.
            let rollbackId = UUID().uuidString
            let rollbackKey = Curve25519.KeyAgreement.PrivateKey()
            harness.defaults.set(rollbackId, forKey: WatchKey.marker)
            harness.items[WatchKey.legacy] = rollbackKey.rawRepresentation
            let retainedBytes = try sealFormat1(recipient: rollbackId, revision: 1,
                                                publicKey: rollbackKey.publicKey.rawRepresentation,
                                                seed: "rollback-seed", favourite: true)

            // Re-upgrading runs WatchReceiver `.launch` -> `.activated` (`publishKey` + `reconcile`).
            var contexts: [[String: Any]] = []
            let receiver = WatchReceiver(ports: .init(
                activate: { .activated },
                retained: { retainedBytes },
                store: { store },
                readKeys: harness.readCandidates,
                stage: harness.files.writeStaged,
                retire: harness.retire,
                provision: harness.load,
                open: { _ in },
                refresh: {},
                reloadComplications: {},
                publish: { contexts.append($0); return .published },
                schedule: { _, _ in }))
            receiver.feed(.launch)

            XCTAssertEqual(try installedValues(store)["seed"] as? String, "rollback-seed",
                           "re-upgrade must import the rollback installation's retained format-1 snapshot")
            XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "true")
            XCTAssertEqual(Set(harness.items.keys), ["recipient.\(rollbackId)", "recipient2.\(rollbackId)"],
                           "re-upgrade must adopt the rollback installation's key instead of deleting it")
            XCTAssertEqual(contexts.last?["installation"] as? String, rollbackId)
            XCTAssertEqual(contexts.last?["publicKey"] as? Data, rollbackKey.publicKey.rawRepresentation)
            XCTAssertNotNil(contexts.last?["publicKey2"] as? Data)
        }
    }

    /// Sequence (3): On the first upgrade, with no format-2 marker file yet and a stale installation
    /// ID in `UserDefaults`, a retained format-1 snapshot authenticated by the unscoped `recipient` key
    /// must select the snapshot's recipient installation ID and apply the snapshot instead of settling unread.
    func testFirstUpgradeWithStaleDefaultsAuthenticatesRetainedSnapshotBeforeChoosingInstallation() throws {
        guard WatchEnvelope.format2Available else { throw XCTSkip("X-Wing requires OS 26") }
        try withStore { store, _, _ in
            let harness = KeyHarness()
            let staleId = UUID().uuidString
            let liveId = UUID().uuidString
            let liveKey = Curve25519.KeyAgreement.PrivateKey()

            // First-upgrade preconditions: no format-2 marker file, stale UUID in UserDefaults,
            // unscoped legacy key in Keychain matching the retained format-1 snapshot for `liveId`.
            XCTAssertNil(try harness.readMarker())
            harness.defaults.set(staleId, forKey: WatchKey.marker)
            harness.items[WatchKey.legacy] = liveKey.rawRepresentation
            let retainedBytes = try sealFormat1(recipient: liveId, revision: 1,
                                                publicKey: liveKey.publicKey.rawRepresentation,
                                                seed: "first-upgrade-seed", favourite: true)

            var contexts: [[String: Any]] = []
            let receiver = WatchReceiver(ports: .init(
                activate: { .activated },
                retained: { retainedBytes },
                store: { store },
                readKeys: harness.readCandidates,
                stage: harness.files.writeStaged,
                retire: harness.retire,
                provision: harness.load,
                open: { _ in },
                refresh: {},
                reloadComplications: {},
                publish: { contexts.append($0); return .published },
                schedule: { _, _ in }))
            receiver.feed(.launch)

            XCTAssertEqual(try installedValues(store)["seed"] as? String, "first-upgrade-seed",
                           "retained snapshot must be applied, not reported settled unread")
            XCTAssertEqual(try installedValues(store)["exact.state.favourite"] as? String, "true")
            XCTAssertEqual(try harness.readMarker()?.installation, liveId, "adopted installation must match the authenticated retained snapshot")
            XCTAssertEqual(Set(harness.items.keys), ["recipient.\(liveId)", "recipient2.\(liveId)"])
            XCTAssertEqual(contexts.last?["installation"] as? String, liveId)
            XCTAssertEqual(contexts.last?["publicKey"] as? Data, liveKey.publicKey.rawRepresentation)
            XCTAssertNotNil(contexts.last?["publicKey2"] as? Data)
        }
    }

    /// `WatchSyncStore.submit` skips reserving a revision and sending when the selected
    /// snapshot values match the last accepted send for that recipient, and sends again
    /// when a selected value or the recipient's key changes.
    func testWatchSyncStoreSkipsReserveAndSendWhenSelectedSnapshotIsUnchanged() throws {
        try withStore { store, _, _ in
            let peerKey = Curve25519.KeyAgreement.PrivateKey()
            let recipient = UUID().uuidString
            let sender = UUID().uuidString
            let peer = try XCTUnwrap(WatchPeer(["installation": recipient, "publicKey": peerKey.publicKey.rawRepresentation]))
            var handed: [WatchEnvelope] = []
            let hand: ([String: Any]) throws -> Void = { context in
                let data = try XCTUnwrap(context["snapshot"] as? Data)
                handed.append(try JSONDecoder().decode(WatchEnvelope.self, from: data))
            }
            let first = store.submit(sender: sender, peer: peer, suite: false, hand: hand)
            if case .accepted = first {} else { XCTFail("expected .accepted, got \(first)") }
            XCTAssertEqual(handed.count, 1)
            XCTAssertEqual(handed[0].revision, 1)

            // Repeated submit with identical values skips reserve & hand completely.
            let second = store.submit(sender: sender, peer: peer, suite: false, hand: hand)
            if case .accepted = second {} else { XCTFail("expected .accepted, got \(second)") }
            XCTAssertEqual(handed.count, 1, "unchanged selected values must not spend a revision or call hand")

            // Rotating the recipient's public key sends a new revision even when values match.
            let rotatedKey = Curve25519.KeyAgreement.PrivateKey()
            let rotatedPeer = try XCTUnwrap(WatchPeer(["installation": recipient, "publicKey": rotatedKey.publicKey.rawRepresentation]))
            let third = store.submit(sender: sender, peer: rotatedPeer, suite: false, hand: hand)
            if case .accepted = third {} else { XCTFail("expected .accepted, got \(third)") }
            XCTAssertEqual(handed.count, 2)
            XCTAssertEqual(handed[1].revision, 2)
        }
    }

    /// `WatchReceive` matches application contexts to skip redundant writes, classifies
    /// permanent vs retryable `WCErrorDomain` codes, stops 32 s retry loops on permanent
    /// errors until foreground/activation, and skips unconditional foreground republishing
    /// once the active key has already been published.
    func testWatchReceiveContextMatchPermanentErrorsAndForegroundRepublish() {
        let keyA = Data([1, 2, 3, 4]), keyB = Data([5, 6, 7, 8])
        let ctx1: [String: Any] = ["installation": "inst-1", "publicKey": keyA, "publicKey2": keyB]
        let ctx2: [String: Any] = ["installation": "inst-1", "publicKey": keyA, "publicKey2": keyB]
        let ctx3: [String: Any] = ["installation": "inst-1", "publicKey": keyB, "publicKey2": keyB]
        XCTAssertTrue(WatchReceive.contextsMatch(ctx1, ctx2))
        XCTAssertFalse(WatchReceive.contextsMatch(ctx1, ctx3))
        XCTAssertFalse(WatchReceive.contextsMatch([:], ctx1))

        for code in [7002, 7005, 7006, 7008, 7009, 7010, 7018, 7019] {
            XCTAssertEqual(WatchReceive.classifyPublishError(domain: "WCErrorDomain", code: code), .permanent, "code \(code)")
        }
        for code in [7001, 7007, 7014] {
            XCTAssertEqual(WatchReceive.classifyPublishError(domain: "WCErrorDomain", code: code), .retryable, "code \(code)")
        }
        XCTAssertEqual(WatchReceive.classifyPublishError(domain: "OtherDomain", code: 7005), .retryable)

        // Permanent publish failure clears keyOwed so no 32 s retry loop runs.
        var state = WatchReceive.State()
        _ = WatchReceive.step(&state, .launch)
        _ = WatchReceive.step(&state, .scene(active: true))
        let act = WatchReceive.step(&state, .activated)
        XCTAssertTrue(act.contains(.publishKey))
        _ = WatchReceive.step(&state, .reconciled(.settled, ready: true))
        let perm = WatchReceive.step(&state, .published(false, permanent: true))
        XCTAssertFalse(state.keyOwed, "permanent WCError must stop automatic retry loop")
        XCTAssertTrue(state.keyPermanentError)
        XCTAssertFalse(WatchReceive.owed(state))
        XCTAssertFalse(perm.contains { if case .schedule = $0 { return true }; return false })

        // Next foreground activation re-checks once.
        _ = WatchReceive.step(&state, .scene(active: false))
        let recheck = WatchReceive.step(&state, .scene(active: true))
        XCTAssertFalse(state.keyPermanentError)
        XCTAssertTrue(recheck.contains(.publishKey))

        // Once published, returning to foreground does not republish unconditionally.
        _ = WatchReceive.step(&state, .published(true))
        XCTAssertTrue(state.keyPublished)
        XCTAssertFalse(state.keyOwed)
        _ = WatchReceive.step(&state, .scene(active: false))
        let fgAgain = WatchReceive.step(&state, .scene(active: true))
        XCTAssertFalse(fgAgain.contains(.publishKey), "already-published key must not republish on every foreground")
    }
}
