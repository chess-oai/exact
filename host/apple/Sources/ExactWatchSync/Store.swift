import CExact
import CryptoKit
import ExactCore
import Foundation

/// No plaintext response enters Runtime's output buffer, Batch or the agent.
final class WatchStore {
    let app: String
    let policy: [String: [String]]
    let grants: String
    private let planURL: URL?
    private var plan: Data?
    private static let floorLimit = 32
    // Nil means every installation is blocked until the durable floor becomes "all".
    private var unrecorded: Set<String>? = []
    /// Process-local salted digest of the last accepted send per recipient installation.
    private var acceptedDigests: [String: String] = [:]
    private var acceptedOrder: [String] = []
    init(bundle: Bundle, watch: Bool) throws {
        guard let config = bundle.object(forInfoDictionaryKey: "ExactWatchSync") as? [String: Any],
              let app = config["app"] as? String, let grants = config["grants"] as? String,
              let policy = config["policy"] as? [String: [String]] else { throw WatchEnvelope.Failure.invalid }
        self.app = app; self.grants = grants; self.policy = policy
        planURL = bundle.bundleURL.appendingPathComponent(watch ? "plans/watch.plan" : "watch-sync.plan")
    }
    init(app: String, policy: [String: [String]], plan: Data, grants: String) {
        self.app = app; self.policy = policy; self.plan = plan; self.grants = grants; planURL = nil
    }
    // Plaintext is confined to this synchronous CryptoKit callback. WatchStore's
    // request and WCSession receive only the envelope returned here.
    private static let seal: @convention(c) (UnsafePointer<UInt8>?, Int, (@convention(c) (UnsafePointer<UInt8>?, Int, Int) -> Void)?, Int) -> Void = { bytes, count, reply, context in
        guard let bytes, let reply else { return }
        do {
            let input = try JSONSerialization.jsonObject(with: Data(bytes: bytes, count: count)) as? [String: Any]
            guard let snapshot = input?["snapshot"] as? [String: Any],
                  let recipient = input?["recipient"] as? String,
                  let number = input?["format"] as? Int, let format = WatchEnvelope.Format(rawValue: number),
                  let encoded = input?["publicKey"] as? String, let key = Data(base64Encoded: encoded) else { return }
            let envelope = try WatchEnvelope.seal(snapshot: snapshot, recipient: recipient, format: format, publicKey: key)
            let output = try WatchEnvelope.outerData(envelope)
            output.withUnsafeBytes { reply($0.bindMemory(to: UInt8.self).baseAddress, $0.count, context) }
        } catch { /* The host returns a value-free refusal. */ }
    }

    func receive(
        _ data: Data,
        read: (WatchEnvelope) throws -> WatchKey.ReceiveState,
        stage: (Data) throws -> Void,
        retire: (WatchKey) -> WatchKey.Retirement
    ) throws -> (WatchReceive.Outcome, retired: Bool) {
        guard let envelope = WatchEnvelope.decode(data),
              let format = WatchEnvelope.Format(rawValue: envelope.format) else { return (.settled, false) }
        let state = try read(envelope)
        var retired = state.publishOwed
        let clear: Data
        switch format {
        case .one:
            let matching = state.candidates.filter {
                $0.installation == envelope.recipient && !$0.retired && $0.key != nil
            }
            var decrypted: Data?
            for candidate in matching {
                if let opened = try? candidate.decrypt(envelope) {
                    decrypted = opened
                    break
                }
            }
            guard let decrypted else { return (.settled, retired) }
            clear = decrypted
        case .two:
            guard let candidate = state.candidates.first(where: {
                $0.installation == envelope.recipient && $0.seed != nil
            }), let decrypted = try? candidate.decrypt(envelope) else {
                return (.settled, retired)
            }
            clear = decrypted
            let needsRetirement = !candidate.markerRetired || candidate.account1 != nil || candidate.hasLegacy || candidate.hasStaged
            var stagedDurable = candidate.explicitlyRetired
            if needsRetirement && !candidate.explicitlyRetired {
                // An authenticated envelope can establish retirement even if the marker write
                // and Keychain deletion both fail, or its X-Wing key is subsequently lost.
                // If staging fails, still attempt marker write and Keychain deletion so
                // format 1 cannot be accepted from the same sender before the retry.
                do {
                    try stage(data)
                    stagedDurable = true
                } catch {
                    stagedDurable = false
                }
            }
            if needsRetirement {
                let outcome = retire(candidate)
                switch outcome {
                case .complete:
                    // Both the retirement marker and Keychain deletion succeeded.
                    retired = true
                case .markerFailed:
                    // Keychain deletion succeeded. Require a durable retirement record (marker
                    // or staged envelope) before importing format 2 so rollback stays distinct
                    // from Curve25519 key loss.
                    retired = true
                    if !stagedDurable { return (.failed, true) }
                case .deletionFailed, .failed:
                    // Keychain deletion gates format-2 import; marker or staged envelope blocks format 1.
                    return (.failed, true)
                }
            }
            assert((candidate.retired && candidate.account1 == nil && !candidate.hasLegacy) || retired)
        }
        guard let snapshot = try? envelope.snapshot(clear) else { return (.settled, retired) }
        do {
            let applied = try request("apply", fields: ["snapshot": snapshot])["applied"] as? Bool == true
            return (applied ? .applied : .settled, retired)
        } catch WatchEnvelope.Failure.refused { return (.settled, retired) }
        catch { return (.failed, retired) }
    }
    /// Whether the store holds no unfinished import.
    func ready() -> Bool { (try? request("ready")) != nil }

    func observe(_ peer: WatchPeer, suite: Bool = WatchEnvelope.format2Available) {
        guard suite, peer.key2 != nil else { return }
        do { _ = try request("observe", fields: floorFields(recipient: peer.installation)) }
        catch { rememberUnrecorded(peer.installation) }
    }

    private func floorFields(recipient: String) -> [String: Any] {
        if let unrecorded { return ["recipient": recipient, "unrecorded": unrecorded.contains(recipient)] }
        return ["recipient": recipient, "unrecorded": "all"]
    }

    private func rememberUnrecorded(_ recipient: String) {
        guard let count = unrecorded?.count, unrecorded?.contains(recipient) == false else { return }
        if count == Self.floorLimit { unrecorded = nil }
        else { unrecorded?.insert(recipient) }
        assert(unrecorded.map { $0.count <= Self.floorLimit && $0.contains(recipient) } ?? true)
    }

    private func recordAccepted(_ digest: String, for recipient: String) {
        if acceptedDigests[recipient] == nil {
            if acceptedOrder.count >= Self.floorLimit {
                let oldest = acceptedOrder.removeFirst()
                acceptedDigests.removeValue(forKey: oldest)
            }
            acceptedOrder.append(recipient)
        }
        acceptedDigests[recipient] = digest
    }

    /// Send one snapshot through `hand`, WatchConnectivity's `updateApplicationContext`.
    /// The revision is spent only once the dictionary `hand` receives is known to fit,
    /// and is given back when `hand` throws: no watch has seen it. When the selected
    /// values, format, and recipient key match the last accepted send for this recipient,
    /// no revision is reserved and `hand` is not called.
    func submit(sender: String, peer: WatchPeer, suite: Bool = WatchEnvelope.format2Available,
                reportFloor: () -> Void = {}, hand: ([String: Any]) throws -> Void) -> WatchSend.Submitted {
        var snapshotReturned = false
        do {
            var fields = floorFields(recipient: peer.installation)
            fields["sender"] = sender
            fields["suite"] = suite
            fields["publicKey"] = peer.key1?.base64EncodedString()
            fields["publicKey2"] = peer.key2?.base64EncodedString()
            fields["acceptedDigest"] = acceptedDigests[peer.installation] ?? ""
            var envelope = try request("snapshot", fields: fields)
            snapshotReturned = true
            if envelope["unchanged"] as? Bool == true { return .accepted }
            let digest = envelope.removeValue(forKey: "digest") as? String
            guard let revision = envelope["revision"] as? NSNumber, let sender = envelope["sender"] as? String else { return .failed }
            let data = try JSONSerialization.data(withJSONObject: envelope, options: [.sortedKeys, .withoutEscapingSlashes])
            let context = try Self.context(for: data)
            _ = try request("reserve", fields: ["sender": sender, "revision": revision])
            do { try hand(context) } catch {
                _ = try? request("release", fields: ["revision": revision])
                return .failed
            }
            if let digest { recordAccepted(digest, for: peer.installation) }
            return .accepted
        } catch WatchEnvelope.Failure.oversized { return .refused(.oversized) }
        catch WatchEnvelope.Failure.noKey(let floored) {
            if floored { reportFloor() }
            return .refused(.noWatch)
        } catch WatchEnvelope.Failure.floorUnavailable {
            if suite, peer.key2 != nil { rememberUnrecorded(peer.installation) }
            return .failed
        } catch {
            // A snapshot request refused before floor recording (for example past the
            // entry byte bound with a large grant list) still records a usable offer.
            if !snapshotReturned, suite, peer.key2 != nil { observe(peer, suite: suite) }
            return .failed
        }
    }
    static func context(for data: Data) throws -> [String: Any] {
        let context: [String: Any] = ["snapshot": data]
        let bytes = try PropertyListSerialization.data(fromPropertyList: context, format: .binary, options: 0).count
        guard bytes <= WatchEnvelope.limit else { throw WatchEnvelope.Failure.oversized }
        assert(context.count == 1 && bytes <= WatchEnvelope.limit)
        return context
    }
    private final class Reply { var bytes = Data() }
    func request(_ operation: String, fields: [String: Any] = [:]) throws -> [String: Any] {
        let plan: Data
        if let cached = self.plan {
            plan = cached
        } else {
            // Keep the observation even if app storage cannot supply the plan yet.
            guard let planURL, let loaded = try? Data(contentsOf: planURL) else {
                if operation == "observe" || operation == "snapshot" { throw WatchEnvelope.Failure.floorUnavailable }
                throw WatchEnvelope.Failure.unavailable
            }
            self.plan = loaded
            plan = loaded
        }
        var request = fields
        request["op"] = operation; request["app"] = app
        if operation != "observe" {
            request["grants"] = grants; request["policy"] = policy
        }
        let input = try JSONSerialization.data(withJSONObject: request, options: [.withoutEscapingSlashes])
        let reply = Reply()
        Owner.shared.sync {
            plan.withUnsafeBytes { p in input.withUnsafeBytes { i in
                exact_watch_store(p.bindMemory(to: UInt8.self).baseAddress, p.count,
                                  i.bindMemory(to: UInt8.self).baseAddress, i.count, Self.seal, { bytes, count, context in
                    let reply = Unmanaged<Reply>.fromOpaque(UnsafeRawPointer(bitPattern: context)!).takeUnretainedValue()
                    reply.bytes = Data(bytes: bytes!, count: count)
                }, Int(bitPattern: Unmanaged.passUnretained(reply).toOpaque()))
            } }
        }
        guard var value = try JSONSerialization.jsonObject(with: reply.bytes) as? [String: Any] else { throw WatchEnvelope.Failure.unavailable }
        if value.removeValue(forKey: "recorded") as? Bool == true, let recipient = fields["recipient"] as? String {
            if unrecorded == nil {
                assert(fields["unrecorded"] as? String == "all")
                unrecorded = []
            } else {
                unrecorded?.remove(recipient)
            }
        }
        guard value["error"] != nil else { return value }
        if value["refused"] as? Bool == true { throw WatchEnvelope.Failure.refused }
        if value["nokey"] as? Bool == true { throw WatchEnvelope.Failure.noKey(floored: value["floored"] as? Bool == true) }
        if value["floorUnavailable"] as? Bool == true { throw WatchEnvelope.Failure.floorUnavailable }
        throw value["oversized"] as? Bool == true ? WatchEnvelope.Failure.oversized : WatchEnvelope.Failure.unavailable
    }
}
