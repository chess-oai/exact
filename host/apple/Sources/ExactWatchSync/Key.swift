import CryptoKit
import Foundation
import Security

struct WatchKeychain {
    var read: (String) throws -> Data?
    var add: (String, Data) throws -> Void
    var rename: (String, String) throws -> Void
    /// Nil deletes the service's recipient items when starting a new installation.
    var delete: (String?) throws -> Void
    var deleteScoped: () throws -> Void

    static func local(service: String) -> Self {
        func query(_ account: String?) -> [String: Any] {
            var fields: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                         kSecAttrService as String: service + ".watch-sync",
                                         kSecAttrSynchronizable as String: false]
            if let account { fields[kSecAttrAccount as String] = account }
            return fields
        }
        let scope = Data("installation".utf8)
        func delete(_ query: [String: Any]) throws {
            let status = SecItemDelete(query as CFDictionary)
            guard status == errSecSuccess || status == errSecItemNotFound else { throw WatchEnvelope.Failure.keychain }
        }
        return Self(read: { account in
            var attributes = query(account)
            attributes[kSecReturnData as String] = true
            var result: CFTypeRef?
            let status = SecItemCopyMatching(attributes as CFDictionary, &result)
            if status == errSecItemNotFound { return nil }
            guard status == errSecSuccess, let bytes = result as? Data else { throw WatchEnvelope.Failure.keychain }
            return bytes
        }, add: { account, bytes in
            var attributes = query(account)
            attributes[kSecAttrGeneric as String] = scope
            attributes[kSecValueData as String] = bytes
            attributes[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            guard SecItemAdd(attributes as CFDictionary, nil) == errSecSuccess else { throw WatchEnvelope.Failure.keychain }
        }, rename: { account, scoped in
            let attributes: [String: Any] = [kSecAttrAccount as String: scoped, kSecAttrGeneric as String: scope]
            guard SecItemUpdate(query(account) as CFDictionary, attributes as CFDictionary) == errSecSuccess else {
                throw WatchEnvelope.Failure.keychain
            }
        }, delete: { account in
            try delete(query(account))
        }, deleteScoped: {
            var scoped = query(nil)
            scoped[kSecAttrGeneric as String] = scope
            try delete(scoped)
        })
    }
}

/// Atomic container files owned by `WatchKey`: the installation marker and the
/// single staged format-2 envelope that makes first-open retirement crash-safe.
struct WatchFiles {
    var readMarker: () throws -> Data?
    var writeMarker: (Data) throws -> Void
    var readStaged: () throws -> Data?
    var writeStaged: (Data) throws -> Void
    var deleteStaged: () throws -> Void

    static func local(markerURL: URL = WatchKey.installationFile) -> Self {
        let stagedURL = WatchKey.stagedURL(for: markerURL)
        func readFile(_ url: URL) throws -> Data? {
            do {
                return try Data(contentsOf: url)
            } catch {
                let failure = error as NSError
                if failure.domain == NSCocoaErrorDomain, failure.code == CocoaError.fileReadNoSuchFile.rawValue { return nil }
                throw error
            }
        }
        func writeFile(_ data: Data, to url: URL) throws {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try data.write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        }
        return Self(
            readMarker: { try readFile(markerURL) },
            writeMarker: { try writeFile($0, to: markerURL) },
            readStaged: { try readFile(stagedURL) },
            writeStaged: { try writeFile($0, to: stagedURL) },
            deleteStaged: {
                do {
                    try FileManager.default.removeItem(at: stagedURL)
                } catch {
                    let failure = error as NSError
                    if failure.domain == NSCocoaErrorDomain, failure.code == CocoaError.fileNoSuchFile.rawValue { return }
                    throw error
                }
            }
        )
    }
}

/// Pure decision functions for the watch's installation marker, Keychain items,
/// staged format-2 envelope and retirement transitions. Both `WatchKey` and the
/// exhaustive protocol search drive these functions directly.
enum WatchKeyMachine {
    enum Staged: Equatable, Hashable {
        case none
        /// Staged envelope parsed as format 2 for `installation` and authenticated with `recipient2.<installation>`.
        case authentic(String)
        /// Staged envelope parsed as format 2 for `installation`, but `recipient2.<installation>` is absent.
        case unverifiable(String)
        /// Staged file exists but is malformed, unrelated, or failed HPKE open.
        case invalid
    }

    struct Observed: Equatable, Hashable {
        let fileMarker: WatchKey.Marker?
        /// The legacy identity from UserDefaults or an authenticated retained format-1 snapshot.
        let defaultsId: String?
        let hasLegacy: Bool
        let hasCurrent1: Bool
        let hasCurrent2: Bool
        let hasDefaultsScoped1: Bool
        let hasDefaultsScoped2: Bool
        let staged: Staged
        let format2Available: Bool
    }

    enum Key1Source: Equatable, Hashable {
        case none
        case scoped(String)
        case legacy
    }

    struct Candidate: Equatable, Hashable {
        let installation: String
        let decrypt1: Key1Source
        let hasKey2: Bool
        let stored1: Key1Source
        let hasLegacy: Bool
        let hasStaged: Bool
        let retired: Bool
        /// A marker or staged envelope bars format 1 even if a legacy key exists.
        let explicitlyRetired: Bool
        let markerRetired: Bool
        let history: WatchKey.RetiredHistory
    }

    struct ReceivePlan: Equatable {
        let candidates: [Candidate]
        /// True when incomplete retirement or a leftover staged file owes a publish/cleanup pass.
        let publishOwed: Bool
    }

    enum Step: Equatable, Hashable {
        case deleteAllKeys
        case deleteScopedKeys
        case deleteKey(String)
        case renameLegacy(to: String)
        case addKey1(String)
        case addKey2(String)
        case writeMarker(WatchKey.Marker)
        case removeDefaultsMarker
        case deleteStaged
    }

    struct Published: Equatable, Hashable {
        let installation: String
        let key1Source: Key1Source
        let hasKey2: Bool
        let retired: Bool
        let explicitlyRetired: Bool
        let markerRetired: Bool
        let account1: String?
        let history: WatchKey.RetiredHistory
        /// True when publication preserved competing unretired keys until reconciliation finishes.
        let deferred: Bool
    }

    struct LoadPlan: Equatable {
        let steps: [Step]
        let result: Published
        /// True when `steps` complete an already-retired installation (so `deleteKey` still runs if `writeMarker` fails).
        let completingRetirement: Bool
    }

    struct RetirePlan: Equatable {
        let writeMarker: WatchKey.Marker?
        let deleteAccounts: [String]
        let removeDefaults: Bool
    }

    private static func scoped1(_ id: String) -> String { "\(WatchKey.legacy).\(id)" }
    private static func scoped2(_ id: String) -> String { "recipient2.\(id)" }

    static func stagedRetires(_ staged: Staged, installation: String, hasKey2: Bool) -> Bool {
        switch staged {
        case let .authentic(id): id == installation
        case let .unverifiable(id): id == installation && !hasKey2
        case .none, .invalid: false
        }
    }

    static func explicitlyRetired(_ marker: WatchKey.Marker, staged: Staged, hasKey2: Bool) -> Bool {
        marker.retired || stagedRetires(staged, installation: marker.installation, hasKey2: hasKey2)
    }

    private static func classifyDefaults(_ id: String, _ o: Observed) -> Bool {
        (!o.hasDefaultsScoped1 && o.hasDefaultsScoped2)
            || stagedRetires(o.staged, installation: id, hasKey2: o.hasDefaultsScoped2)
    }

    static func planReceive(_ o: Observed) throws -> ReceivePlan {
        let hasStaged = o.staged != .none
        func receiveDefaults(_ d: String, history: WatchKey.RetiredHistory) throws -> ReceivePlan {
            if classifyDefaults(d, o) {
                guard o.hasDefaultsScoped2 else {
                    return ReceivePlan(candidates: [], publishOwed: hasStaged || o.hasDefaultsScoped1 || o.hasLegacy)
                }
                guard o.format2Available else { throw WatchEnvelope.Failure.unavailable }
                let explicit = stagedRetires(o.staged, installation: d, hasKey2: true)
                var candidates: [Candidate] = []
                if !explicit, o.hasLegacy {
                    candidates.append(Candidate(
                        installation: d,
                        decrypt1: .legacy,
                        hasKey2: false,
                        stored1: .legacy,
                        hasLegacy: true,
                        hasStaged: hasStaged,
                        retired: false,
                        explicitlyRetired: false,
                        markerRetired: false,
                        history: history))
                }
                candidates.append(Candidate(
                    installation: d,
                    decrypt1: .none,
                    hasKey2: true,
                    stored1: o.hasDefaultsScoped1 ? .scoped(d) : .none,
                    hasLegacy: o.hasLegacy,
                    hasStaged: hasStaged,
                    retired: true,
                    explicitlyRetired: explicit,
                    markerRetired: false,
                    history: history.recording(d)))
                return ReceivePlan(candidates: candidates, publishOwed: true)
            }
            var candidates: [Candidate] = []
            if o.hasLegacy {
                candidates.append(Candidate(
                    installation: d,
                    decrypt1: .legacy,
                    hasKey2: false,
                    stored1: .legacy,
                    hasLegacy: true,
                    hasStaged: hasStaged,
                    retired: false,
                    explicitlyRetired: false,
                    markerRetired: false,
                    history: history))
            }
            if o.hasDefaultsScoped1 {
                candidates.append(Candidate(
                    installation: d,
                    decrypt1: .scoped(d),
                    hasKey2: o.format2Available && o.hasDefaultsScoped2,
                    stored1: .scoped(d),
                    hasLegacy: o.hasLegacy,
                    hasStaged: hasStaged,
                    retired: false,
                    explicitlyRetired: false,
                    markerRetired: false,
                    history: history))
            }
            return ReceivePlan(candidates: candidates, publishOwed: hasStaged)
        }

        if let m = o.fileMarker {
            let explicit = explicitlyRetired(m, staged: o.staged, hasKey2: o.hasCurrent2)
            if explicit {
                guard o.hasCurrent2 else {
                    return ReceivePlan(candidates: [], publishOwed: hasStaged || o.hasCurrent1 || o.hasLegacy)
                }
                guard o.format2Available else { throw WatchEnvelope.Failure.unavailable }
                let candidate = Candidate(
                    installation: m.installation,
                    decrypt1: .none,
                    hasKey2: true,
                    stored1: o.hasCurrent1 ? .scoped(m.installation) : .none,
                    hasLegacy: o.hasLegacy,
                    hasStaged: hasStaged,
                    retired: true,
                    explicitlyRetired: true,
                    markerRetired: m.retired,
                    history: m.history.recording(m.installation))
                let incomplete = !m.retired || o.hasCurrent1 || o.hasLegacy || hasStaged
                return ReceivePlan(candidates: [candidate], publishOwed: incomplete)
            }

            if !o.hasCurrent1 && o.hasCurrent2 {
                // Curve25519 was lost alone before format 2 ever opened: keep this installation
                // hybrid-only while allowing an unretired rollback's legacy key to reconcile.
                guard o.format2Available else { throw WatchEnvelope.Failure.unavailable }
                var candidates: [Candidate] = []
                if let d = o.defaultsId, !m.history.contains(d), o.hasLegacy {
                    candidates.append(Candidate(
                        installation: d,
                        decrypt1: .legacy,
                        hasKey2: false,
                        stored1: .legacy,
                        hasLegacy: true,
                        hasStaged: hasStaged,
                        retired: false,
                        explicitlyRetired: false,
                        markerRetired: false,
                        history: m.history))
                }
                candidates.append(Candidate(
                    installation: m.installation,
                    decrypt1: .none,
                    hasKey2: true,
                    stored1: .none,
                    hasLegacy: o.hasLegacy,
                    hasStaged: hasStaged,
                    retired: true,
                    explicitlyRetired: false,
                    markerRetired: false,
                    history: m.history.recording(m.installation)))
                return ReceivePlan(candidates: candidates, publishOwed: true)
            }

            if !o.hasCurrent1 && !o.hasCurrent2 {
                if let d = o.defaultsId, !m.history.contains(d) {
                    return try receiveDefaults(d, history: m.history)
                }
                return ReceivePlan(candidates: [], publishOwed: hasStaged)
            }
            assert(o.hasCurrent1)
            var candidates: [Candidate] = []
            if let d = o.defaultsId, !m.history.contains(d), o.hasLegacy {
                candidates.append(Candidate(
                    installation: d,
                    decrypt1: .legacy,
                    hasKey2: false,
                    stored1: .legacy,
                    hasLegacy: true,
                    hasStaged: hasStaged,
                    retired: false,
                    explicitlyRetired: false,
                    markerRetired: false,
                    history: m.history))
            }
            candidates.append(Candidate(
                installation: m.installation,
                decrypt1: .scoped(m.installation),
                hasKey2: o.format2Available && o.hasCurrent2,
                stored1: .scoped(m.installation),
                hasLegacy: o.hasLegacy,
                hasStaged: hasStaged,
                retired: false,
                explicitlyRetired: false,
                markerRetired: false,
                history: m.history))
            return ReceivePlan(candidates: candidates, publishOwed: hasStaged)
        }

        guard let d = o.defaultsId else {
            return ReceivePlan(candidates: [], publishOwed: hasStaged)
        }
        return try receiveDefaults(d, history: .ids([]))
    }

    static func planRetire(
        installation: String,
        markerRetired: Bool,
        account1: String?,
        hasLegacy: Bool,
        history: WatchKey.RetiredHistory
    ) -> RetirePlan {
        let marker = markerRetired
            ? nil
            : WatchKey.Marker(installation: installation, retired: true, history: history.recording(installation))
        var deletes: [String] = []
        if let account1 { deletes.append(account1) }
        if hasLegacy, account1 != WatchKey.legacy { deletes.append(WatchKey.legacy) }
        return RetirePlan(writeMarker: marker, deleteAccounts: deletes, removeDefaults: true)
    }

    static func planLoad(_ o: Observed, freshId: String, reconcilePending: Bool = false) throws -> LoadPlan {
        assert(UUID(uuidString: freshId)?.uuidString == freshId)
        let hasStaged = o.staged != .none
        let invalidStageSteps: [Step] = o.staged == .invalid ? [.deleteStaged] : []

        func unretired(
            _ id: String,
            steps: [Step],
            hasKey2: Bool = o.format2Available,
            history: WatchKey.RetiredHistory,
            deferred: Bool = false
        ) -> LoadPlan {
            LoadPlan(
                steps: steps,
                result: Published(
                    installation: id,
                    key1Source: .scoped(id),
                    hasKey2: hasKey2,
                    retired: false,
                    explicitlyRetired: false,
                    markerRetired: false,
                    account1: scoped1(id),
                    history: history,
                    deferred: deferred),
                completingRetirement: false)
        }

        func provisionFresh(history: WatchKey.RetiredHistory) -> LoadPlan {
            assert(o.fileMarker == nil || freshId != o.fileMarker?.installation)
            var steps: [Step] = [
                .deleteAllKeys,
                .writeMarker(WatchKey.Marker(installation: freshId, retired: false, history: history)),
            ]
            if hasStaged { steps.append(.deleteStaged) }
            if o.defaultsId != nil { steps.append(.removeDefaultsMarker) }
            steps.append(.addKey1(scoped1(freshId)))
            if o.format2Available { steps.append(.addKey2(scoped2(freshId))) }
            return unretired(freshId, steps: steps, history: history)
        }

        func finishRetired(
            installation: String,
            markerRetired: Bool,
            hasScoped1: Bool,
            history: WatchKey.RetiredHistory
        ) throws -> LoadPlan {
            guard o.format2Available else { throw WatchEnvelope.Failure.unavailable }
            let updatedHistory = history.recording(installation)
            var steps: [Step] = []
            if !markerRetired {
                steps.append(.writeMarker(WatchKey.Marker(installation: installation, retired: true, history: updatedHistory)))
            }
            if hasScoped1 { steps.append(.deleteKey(scoped1(installation))) }
            if o.hasLegacy { steps.append(.deleteKey(WatchKey.legacy)) }
            if o.defaultsId != nil { steps.append(.removeDefaultsMarker) }
            if hasStaged { steps.append(.deleteStaged) }
            return LoadPlan(
                steps: steps,
                result: Published(
                    installation: installation,
                    key1Source: .none,
                    hasKey2: true,
                    retired: true,
                    explicitlyRetired: true,
                    markerRetired: true,
                    account1: nil,
                    history: updatedHistory,
                    deferred: false),
                completingRetirement: true)
        }

        func keepHybridOnlyAfterKey1Loss(
            installation: String,
            fileMarker: WatchKey.Marker?,
            history: WatchKey.RetiredHistory
        ) throws -> LoadPlan {
            guard o.format2Available else { throw WatchEnvelope.Failure.unavailable }
            // Keep Curve25519 key loss distinct from authenticated format-2 retirement:
            // advertise X-Wing alone without setting `marker.retired` or recording `installation`
            // in retired history, so a subsequent older-binary rollback is not misclassified as retired.
            let target = WatchKey.Marker(installation: installation, retired: false, history: history)
            var steps: [Step] = []
            if fileMarker != target { steps.append(.writeMarker(target)) }
            if o.hasLegacy { steps.append(.deleteKey(WatchKey.legacy)) }
            if o.defaultsId != nil { steps.append(.removeDefaultsMarker) }
            if hasStaged { steps.append(.deleteStaged) }
            return LoadPlan(
                steps: steps,
                result: Published(
                    installation: installation,
                    key1Source: .none,
                    hasKey2: true,
                    retired: true,
                    explicitlyRetired: false,
                    markerRetired: false,
                    account1: nil,
                    history: history,
                    deferred: false),
                completingRetirement: false)
        }

        func deferHybridCleanup(_ id: String, history: WatchKey.RetiredHistory) throws -> LoadPlan {
            guard o.format2Available else { throw WatchEnvelope.Failure.unavailable }
            return LoadPlan(
                steps: invalidStageSteps,
                result: Published(
                    installation: id,
                    key1Source: .none,
                    hasKey2: true,
                    retired: true,
                    explicitlyRetired: false,
                    markerRetired: false,
                    account1: nil,
                    history: history.recording(id),
                    deferred: true),
                completingRetirement: false)
        }

        func adoptDefaults(_ d: String, history: WatchKey.RetiredHistory) throws -> LoadPlan {
            if classifyDefaults(d, o) {
                if o.hasDefaultsScoped2 {
                    let explicit = stagedRetires(o.staged, installation: d, hasKey2: true)
                    if explicit {
                        return try finishRetired(
                            installation: d,
                            markerRetired: false,
                            hasScoped1: o.hasDefaultsScoped1,
                            history: history)
                    }
                    if o.hasLegacy, reconcilePending {
                        return try deferHybridCleanup(d, history: history)
                    }
                    return try keepHybridOnlyAfterKey1Loss(
                        installation: d,
                        fileMarker: o.fileMarker,
                        history: history)
                }
                return provisionFresh(history: history.recording(d))
            }
            if o.hasDefaultsScoped1 && o.hasLegacy && reconcilePending {
                // Preserve both competing unretired keys until reconciliation finishes.
                return unretired(d, steps: invalidStageSteps, hasKey2: o.format2Available && o.hasDefaultsScoped2, history: history, deferred: true)
            }
            assert(o.hasDefaultsScoped1 || o.hasLegacy)
            let target = WatchKey.Marker(installation: d, retired: false, history: history)
            var steps: [Step] = []
            // Write the atomic marker before mutating Keychain items so a rollback after
            // rename never leaves an unanchored scoped key.
            if o.fileMarker != target { steps.append(.writeMarker(target)) }
            if !o.hasDefaultsScoped1 {
                steps.append(.deleteScopedKeys)
                steps.append(.renameLegacy(to: scoped1(d)))
            } else if o.hasLegacy {
                steps.append(.deleteKey(WatchKey.legacy))
            }
            if hasStaged { steps.append(.deleteStaged) }
            steps.append(.removeDefaultsMarker)
            if !o.hasDefaultsScoped2 && o.format2Available { steps.append(.addKey2(scoped2(d))) }
            return unretired(d, steps: steps, history: history)
        }

        if let m = o.fileMarker {
            let explicit = explicitlyRetired(m, staged: o.staged, hasKey2: o.hasCurrent2)
            if explicit {
                if o.hasCurrent2 {
                    return try finishRetired(
                        installation: m.installation,
                        markerRetired: m.retired,
                        hasScoped1: o.hasCurrent1,
                        history: m.history)
                }
                return provisionFresh(history: m.history.recording(m.installation))
            }

            let adoptable = o.defaultsId.flatMap { !m.history.contains($0) ? $0 : nil }
            if !o.hasCurrent1 && o.hasCurrent2 {
                guard o.format2Available else { throw WatchEnvelope.Failure.unavailable }
                if let d = adoptable, o.hasLegacy {
                    if reconcilePending {
                        return try deferHybridCleanup(m.installation, history: m.history)
                    }
                    if d != m.installation { return try adoptDefaults(d, history: m.history) }
                }
                return try keepHybridOnlyAfterKey1Loss(
                    installation: m.installation,
                    fileMarker: m,
                    history: m.history)
            }

            if let d = adoptable, o.hasLegacy, o.hasCurrent1 {
                if reconcilePending {
                    return unretired(m.installation, steps: invalidStageSteps, hasKey2: o.format2Available && o.hasCurrent2, history: m.history, deferred: true)
                }
                if d != m.installation {
                    return try adoptDefaults(d, history: m.history)
                }
                var steps: [Step] = [.deleteKey(WatchKey.legacy)]
                if hasStaged { steps.append(.deleteStaged) }
                steps.append(.removeDefaultsMarker)
                if !o.hasCurrent2 && o.format2Available { steps.append(.addKey2(scoped2(m.installation))) }
                return unretired(m.installation, steps: steps, history: m.history)
            }

            if let d = adoptable, !o.hasCurrent1 && !o.hasCurrent2,
               (o.hasDefaultsScoped1 || o.hasDefaultsScoped2 || o.hasLegacy) {
                return try adoptDefaults(d, history: m.history)
            }

            if o.hasCurrent1 {
                var steps: [Step] = []
                if o.hasLegacy { steps.append(.deleteKey(WatchKey.legacy)) }
                if hasStaged { steps.append(.deleteStaged) }
                if o.defaultsId != nil { steps.append(.removeDefaultsMarker) }
                if !o.hasCurrent2 && o.format2Available { steps.append(.addKey2(scoped2(m.installation))) }
                return unretired(m.installation, steps: steps, history: m.history)
            }

            return provisionFresh(history: m.history)
        }

        if let d = o.defaultsId, (o.hasDefaultsScoped1 || o.hasDefaultsScoped2 || o.hasLegacy) {
            return try adoptDefaults(d, history: .ids([]))
        }

        return provisionFresh(history: .ids([]))
    }
}

struct WatchKey {
    enum Retirement: Equatable {
        case complete
        /// The installation marker recorded retirement, but Keychain deletion failed.
        case deletionFailed
        /// Keychain deletion succeeded (durably retiring format 1), but the marker write failed.
        case markerFailed
        /// Both marker write and Keychain deletion failed; the staged envelope keeps retirement durable.
        case failed
    }

    enum RetiredHistory: Equatable, Hashable {
        static let limit = 32
        case ids([String])
        case all

        func contains(_ id: String) -> Bool {
            switch self {
            case let .ids(ids): ids.contains(id)
            case .all: true
            }
        }

        func recording(_ id: String) -> Self {
            assert(UUID(uuidString: id)?.uuidString == id)
            switch self {
            case .all: return .all
            case let .ids(ids):
                assert(ids.count <= Self.limit)
                if ids.contains(id) { return .ids(ids) }
                return ids.count == Self.limit ? .all : .ids(ids + [id])
            }
        }
    }

    struct Marker: Equatable, Hashable {
        let installation: String
        let retired: Bool
        let history: RetiredHistory

        init(installation: String, retired: Bool, history: RetiredHistory) {
            assert(UUID(uuidString: installation)?.uuidString == installation)
            let normalized = retired ? history.recording(installation) : history
            assert(!retired || normalized.contains(installation))
            self.installation = installation
            self.retired = retired
            self.history = normalized
        }
    }

    struct ReceiveState {
        let candidates: [WatchKey]
        let publishOwed: Bool
    }

    static let marker = "exact.watch.installation"
    static let legacy = "recipient"
    private static let retiredLine = "retired"
    private static let historyPrefix = "history "
    private static let historyAll = "history all"
    static let installationFile = URL.applicationSupportDirectory.appendingPathComponent("exact.watch.installation")

    static func stagedURL(for markerURL: URL) -> URL {
        markerURL.deletingLastPathComponent().appendingPathComponent(markerURL.lastPathComponent + ".pending")
    }

    let installation: String
    /// Non-nil only while format 1 has not been retired and its Keychain item is present.
    let key: Curve25519.KeyAgreement.PrivateKey?
    let seed: Data?
    /// The Keychain account holding a format-1 key, if present; may outlive `retired` until deletion succeeds.
    let account1: String?
    /// Whether an unscoped legacy `recipient` item was observed alongside this key.
    let hasLegacy: Bool
    /// Whether a staged format-2 file was observed on disk.
    let hasStaged: Bool
    /// Whether this candidate opens only format 2.
    let retired: Bool
    /// Whether a marker or staged envelope bars format 1 even if a legacy key exists.
    let explicitlyRetired: Bool
    /// Whether the marker file on disk already records retirement for `installation`.
    let markerRetired: Bool
    /// Prior and current retired installation IDs preserved across replacements.
    let history: RetiredHistory

    var publicKey2: Data? {
        get throws {
            guard let seed else { return nil }
            guard #available(iOS 26, macOS 26, watchOS 26, tvOS 26, visionOS 26, *) else { throw WatchEnvelope.Failure.unavailable }
            return try XWingMLKEM768X25519.PrivateKey(seedRepresentation: seed, publicKey: nil).publicKey.rawRepresentation
        }
    }

    func context() throws -> [String: Any] {
        assert(!retired || key == nil)
        var context: [String: Any] = ["installation": installation]
        context["publicKey"] = key?.publicKey.rawRepresentation
        context["publicKey2"] = try publicKey2
        assert((context["publicKey"] != nil) == (key != nil) && (context["publicKey2"] != nil) == (seed != nil))
        return context
    }

    func decrypt(_ envelope: WatchEnvelope) throws -> Data {
        assert(!retired || key == nil)
        return try envelope.decrypt(recipient: installation, key: key, seed: seed)
    }

    func retire(
        in keys: WatchKeychain,
        files: WatchFiles = .local(),
        defaults: UserDefaults? = nil
    ) -> Retirement {
        let scoped = "\(Self.legacy).\(installation)"
        assert(seed != nil && (account1 == nil || account1 == scoped))
        let plan = WatchKeyMachine.planRetire(
            installation: installation,
            markerRetired: markerRetired,
            account1: account1,
            hasLegacy: hasLegacy,
            history: history)
        var markerWritten = plan.writeMarker == nil
        if let marker = plan.writeMarker {
            do {
                try files.writeMarker(Self.encodeMarker(marker))
                markerWritten = true
            } catch {
                markerWritten = false
            }
        }
        var keysDeleted = true
        for account in plan.deleteAccounts {
            do {
                try keys.delete(account)
            } catch {
                keysDeleted = false
            }
        }
        if markerWritten && keysDeleted {
            if plan.removeDefaults, let defaults, defaults.object(forKey: Self.marker) != nil {
                defaults.removeObject(forKey: Self.marker)
            }
            try? files.deleteStaged()
            return .complete
        }
        switch (markerWritten, keysDeleted) {
        case (true, false): return .deletionFailed
        case (false, true): return .markerFailed
        default: return .failed
        }
    }

    /// Reconciliation never creates keys in response to a retained context.
    static func readCandidates(
        defaults: UserDefaults,
        keys: WatchKeychain,
        files: WatchFiles = .local(),
        envelope: WatchEnvelope? = nil
    ) throws -> ReceiveState {
        let snap = try observe(defaults: defaults, keys: keys, files: files, retained: { envelope })
        let plan = try WatchKeyMachine.planReceive(snap.observed)
        let candidates = try plan.candidates.map { try snap.materialize($0) }
        return ReceiveState(candidates: candidates, publishOwed: plan.publishOwed)
    }

    static func read(
        defaults: UserDefaults,
        keys: WatchKeychain,
        files: WatchFiles = .local()
    ) throws -> Self? {
        try readCandidates(defaults: defaults, keys: keys, files: files).candidates.first
    }

    /// Only publication provisions missing keys. A hybrid installation keeps its identity.
    static func load(
        defaults: UserDefaults,
        keys: WatchKeychain,
        files: WatchFiles = .local(),
        reconcilePending: Bool = false,
        retained: () -> WatchEnvelope? = { nil }
    ) throws -> (key: Self, deferred: Bool) {
        let snap = try observe(defaults: defaults, keys: keys, files: files, retained: retained)
        var freshId = UUID().uuidString
        while freshId == snap.observed.fileMarker?.installation { freshId = UUID().uuidString }
        let plan = try WatchKeyMachine.planLoad(snap.observed, freshId: freshId, reconcilePending: reconcilePending)

        var key1ByAccount = snap.key1ByAccount
        var seedByAccount = snap.seedByAccount
        var stagedPresent = snap.observed.staged != .none

        if plan.completingRetirement {
            var markerWritten = true
            var keysDeleted = true
            for step in plan.steps {
                switch step {
                case let .writeMarker(marker):
                    do { try files.writeMarker(encodeMarker(marker)) } catch { markerWritten = false }
                case let .deleteKey(account):
                    do { try keys.delete(account); key1ByAccount.removeValue(forKey: account) } catch { keysDeleted = false }
                case .removeDefaultsMarker:
                    if markerWritten && keysDeleted, defaults.object(forKey: Self.marker) != nil {
                        defaults.removeObject(forKey: Self.marker)
                    }
                case .deleteStaged:
                    if markerWritten && keysDeleted {
                        try files.deleteStaged()
                        stagedPresent = false
                    }
                default:
                    assertionFailure("unexpected step in retirement completion: \(step)")
                }
            }
            guard markerWritten && keysDeleted else { throw WatchEnvelope.Failure.keychain }
        } else {
            for step in plan.steps {
                switch step {
                case .deleteAllKeys:
                    try keys.delete(nil)
                    key1ByAccount.removeAll()
                    seedByAccount.removeAll()
                case .deleteScopedKeys:
                    try keys.deleteScoped()
                    key1ByAccount = key1ByAccount.filter { $0.key == legacy }
                    seedByAccount.removeAll()
                case let .deleteKey(account):
                    try keys.delete(account)
                    key1ByAccount.removeValue(forKey: account)
                    seedByAccount.removeValue(forKey: account)
                case let .renameLegacy(to: scoped):
                    try keys.rename(legacy, scoped)
                    key1ByAccount[scoped] = key1ByAccount.removeValue(forKey: legacy)
                case let .addKey1(scoped):
                    let fresh = Curve25519.KeyAgreement.PrivateKey()
                    try keys.add(scoped, fresh.rawRepresentation)
                    key1ByAccount[scoped] = fresh
                case let .addKey2(scoped):
                    guard #available(iOS 26, macOS 26, watchOS 26, tvOS 26, visionOS 26, *) else {
                        throw WatchEnvelope.Failure.unavailable
                    }
                    let bytes = try XWingMLKEM768X25519.PrivateKey().seedRepresentation
                    try keys.add(scoped, bytes)
                    seedByAccount[scoped] = bytes
                case let .writeMarker(marker):
                    try files.writeMarker(encodeMarker(marker))
                case .removeDefaultsMarker:
                    if defaults.object(forKey: Self.marker) != nil { defaults.removeObject(forKey: Self.marker) }
                case .deleteStaged:
                    try files.deleteStaged()
                    stagedPresent = false
                }
            }
        }

        let r = plan.result
        let loadedKey1: Curve25519.KeyAgreement.PrivateKey?
        switch r.key1Source {
        case .none: loadedKey1 = nil
        case .legacy: loadedKey1 = key1ByAccount[legacy]
        case let .scoped(id): loadedKey1 = key1ByAccount["\(legacy).\(id)"]
        }
        let loadedSeed = r.hasKey2 ? seedByAccount["recipient2.\(r.installation)"] : nil
        let key = Self(
            installation: r.installation,
            key: loadedKey1,
            seed: loadedSeed,
            account1: r.account1,
            hasLegacy: key1ByAccount[legacy] != nil,
            hasStaged: stagedPresent,
            retired: r.retired,
            explicitlyRetired: r.explicitlyRetired,
            markerRetired: r.markerRetired,
            history: r.history)
        return (key, r.deferred)
    }

    private struct Snapshot {
        let observed: WatchKeyMachine.Observed
        let key1ByAccount: [String: Curve25519.KeyAgreement.PrivateKey]
        let seedByAccount: [String: Data]

        func materialize(_ c: WatchKeyMachine.Candidate) throws -> WatchKey {
            assert(!c.explicitlyRetired || c.retired)
            let key1: Curve25519.KeyAgreement.PrivateKey?
            switch c.decrypt1 {
            case .none: key1 = nil
            case .legacy: key1 = key1ByAccount[WatchKey.legacy]
            case let .scoped(id): key1 = key1ByAccount["\(WatchKey.legacy).\(id)"]
            }
            let account1: String?
            switch c.stored1 {
            case .none: account1 = nil
            case .legacy: account1 = WatchKey.legacy
            case let .scoped(id): account1 = "\(WatchKey.legacy).\(id)"
            }
            let seed = c.hasKey2 ? seedByAccount["recipient2.\(c.installation)"] : nil
            return WatchKey(
                installation: c.installation,
                key: key1,
                seed: seed,
                account1: account1,
                hasLegacy: c.hasLegacy,
                hasStaged: c.hasStaged,
                retired: c.retired,
                explicitlyRetired: c.explicitlyRetired,
                markerRetired: c.markerRetired,
                history: c.history)
        }
    }

    private static func observe(
        defaults: UserDefaults,
        keys: WatchKeychain,
        files: WatchFiles,
        retained: () -> WatchEnvelope?
    ) throws -> Snapshot {
        let fileMarker = try files.readMarker().map(decodeMarker)
        let stagedData = try files.readStaged()
        let recordedDefaultsId = legacyMarker(in: defaults)

        var key1ByAccount: [String: Curve25519.KeyAgreement.PrivateKey] = [:]
        var seedByAccount: [String: Data] = [:]

        func validateSeed(_ raw: Data) throws -> Data {
            if WatchEnvelope.format2Available {
                guard #available(iOS 26, macOS 26, watchOS 26, tvOS 26, visionOS 26, *) else {
                    throw WatchEnvelope.Failure.unavailable
                }
                _ = try XWingMLKEM768X25519.PrivateKey(seedRepresentation: raw, publicKey: nil)
            }
            return raw
        }

        func readPair(for id: String, decode1: Bool) throws -> (Bool, Bool) {
            let acc1 = "\(legacy).\(id)"
            let acc2 = "recipient2.\(id)"
            let raw1 = try keys.read(acc1)
            let raw2 = try keys.read(acc2)
            if let raw1, decode1 { key1ByAccount[acc1] = try Curve25519.KeyAgreement.PrivateKey(rawRepresentation: raw1) }
            if let raw2 { seedByAccount[acc2] = try validateSeed(raw2) }
            return (raw1 != nil, raw2 != nil)
        }

        var hasCurrent1 = false
        var hasCurrent2 = false
        if let m = fileMarker {
            (hasCurrent1, hasCurrent2) = try readPair(for: m.installation, decode1: !m.retired)
        }

        var hasDefaults1 = false
        var hasDefaults2 = false
        if let d = recordedDefaultsId {
            if d == fileMarker?.installation {
                (hasDefaults1, hasDefaults2) = (hasCurrent1, hasCurrent2)
            } else if fileMarker == nil || (!hasCurrent1 && !hasCurrent2) {
                (hasDefaults1, hasDefaults2) = try readPair(for: d, decode1: true)
            }
        }

        let staged = classifyStaged(stagedData, fileMarker: fileMarker, defaultsId: recordedDefaultsId, seedByAccount: seedByAccount)

        // A retirement retry must account for a legacy key even after deleting the scoped key.
        var hasLegacy = false
        var defaultsId = recordedDefaultsId
        if fileMarker != nil || recordedDefaultsId != nil, let raw = try keys.read(legacy) {
            let currentRetired = fileMarker.map {
                WatchKeyMachine.explicitlyRetired($0, staged: staged, hasKey2: hasCurrent2)
            } ?? false
            func permitsLegacy(_ id: String, hasKey2: Bool) -> Bool {
                !currentRetired && fileMarker?.history.contains(id) != true
                    && !WatchKeyMachine.stagedRetires(staged, installation: id, hasKey2: hasKey2)
            }
            // The older binary may have published the key before UserDefaults flushed its identity,
            // including on the first upgrade before any format-2 marker file exists.
            var legacyKey: Curve25519.KeyAgreement.PrivateKey?
            if !currentRetired,
               let envelope = retained(), envelope.format == WatchEnvelope.Format.one.rawValue,
               envelope.recipient != recordedDefaultsId,
               UUID(uuidString: envelope.recipient)?.uuidString == envelope.recipient,
               permitsLegacy(envelope.recipient, hasKey2: envelope.recipient == fileMarker?.installation && hasCurrent2) {
                let key = try Curve25519.KeyAgreement.PrivateKey(rawRepresentation: raw)
                legacyKey = key
                if (try? envelope.decrypt(recipient: envelope.recipient, key: key, seed: nil)) != nil {
                    defaultsId = envelope.recipient
                    (hasDefaults1, hasDefaults2) = defaultsId == fileMarker?.installation ? (hasCurrent1, hasCurrent2) : (false, false)
                }
            }
            if let id = defaultsId, permitsLegacy(id, hasKey2: hasDefaults2) {
                key1ByAccount[legacy] = try legacyKey ?? Curve25519.KeyAgreement.PrivateKey(rawRepresentation: raw)
            }
            hasLegacy = true
        }

        let observed = WatchKeyMachine.Observed(
            fileMarker: fileMarker,
            defaultsId: defaultsId,
            hasLegacy: hasLegacy,
            hasCurrent1: hasCurrent1,
            hasCurrent2: hasCurrent2,
            hasDefaultsScoped1: hasDefaults1,
            hasDefaultsScoped2: hasDefaults2,
            staged: staged,
            format2Available: WatchEnvelope.format2Available)
        return Snapshot(observed: observed, key1ByAccount: key1ByAccount, seedByAccount: seedByAccount)
    }

    private static func classifyStaged(
        _ data: Data?,
        fileMarker: Marker?,
        defaultsId: String?,
        seedByAccount: [String: Data]
    ) -> WatchKeyMachine.Staged {
        guard let data else { return .none }
        guard let envelope = WatchEnvelope.decode(data),
              envelope.format == WatchEnvelope.Format.two.rawValue,
              envelope.hasValidHeader() else { return .invalid }
        let target = envelope.recipient
        guard target == fileMarker?.installation || target == defaultsId else { return .invalid }
        guard let seed = seedByAccount["recipient2.\(target)"] else { return .unverifiable(target) }
        guard (try? envelope.decrypt(recipient: target, key: nil, seed: seed)) != nil else { return .invalid }
        return .authentic(target)
    }

    private static func legacyMarker(in defaults: UserDefaults) -> String? {
        defaults.string(forKey: marker).flatMap { UUID(uuidString: $0)?.uuidString == $0 ? $0 : nil }
    }

    static func decodeMarker(_ data: Data) throws -> Marker {
        guard let contents = String(data: data, encoding: .utf8) else { throw WatchEnvelope.Failure.invalid }
        let lines = contents.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        guard let installation = lines.first, UUID(uuidString: installation)?.uuidString == installation else {
            throw WatchEnvelope.Failure.invalid
        }
        var index = 1
        var retired = false
        if index < lines.count, lines[index] == retiredLine {
            retired = true
            index += 1
        }
        let remaining = lines[index...]
        let history: RetiredHistory
        if remaining.isEmpty {
            history = .ids([])
        } else if remaining.count == 1, remaining.first == historyAll {
            history = .all
        } else {
            guard remaining.count <= RetiredHistory.limit else { throw WatchEnvelope.Failure.invalid }
            var ids: [String] = []
            var seen: Set<String> = []
            for line in remaining {
                guard line.hasPrefix(historyPrefix) else { throw WatchEnvelope.Failure.invalid }
                let id = String(line.dropFirst(historyPrefix.count))
                guard UUID(uuidString: id)?.uuidString == id, seen.insert(id).inserted else {
                    throw WatchEnvelope.Failure.invalid
                }
                ids.append(id)
            }
            history = .ids(ids)
        }
        return Marker(installation: installation, retired: retired, history: history)
    }

    static func encodeMarker(_ marker: Marker) -> Data {
        assert(UUID(uuidString: marker.installation)?.uuidString == marker.installation)
        assert(!marker.retired || marker.history.contains(marker.installation))
        var lines = [marker.installation]
        if marker.retired { lines.append(retiredLine) }
        switch marker.history {
        case .all: lines.append(historyAll)
        case let .ids(ids):
            assert(ids.count <= RetiredHistory.limit)
            for id in ids { lines.append(historyPrefix + id) }
        }
        return Data(lines.joined(separator: "\n").utf8)
    }
}

struct WatchPeer {
    let installation: String
    let key1: Data?
    let key2: Data?

    init?(_ context: [String: Any]) {
        guard let id = context["installation"] as? String, let uuid = UUID(uuidString: id) else { return nil }
        installation = uuid.uuidString
        key1 = (context["publicKey"] as? Data).flatMap { bytes in
            (try? Curve25519.KeyAgreement.PublicKey(rawRepresentation: bytes)) == nil ? nil : bytes
        }
        if #available(iOS 26, macOS 26, watchOS 26, tvOS 26, visionOS 26, *),
           let bytes = context["publicKey2"] as? Data, bytes.count == WatchEnvelope.publicKey2Bytes,
           (try? XWingMLKEM768X25519.PublicKey(rawRepresentation: bytes)) != nil {
            key2 = bytes
        } else {
            key2 = nil
        }
    }
}
