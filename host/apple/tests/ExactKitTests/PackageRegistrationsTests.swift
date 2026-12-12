import CExact
import XCTest

final class PackageRegistrationsTests: XCTestCase {
    func testAReleaseDuringPreflightPreventsInstallation() throws {
        let module = try RegistrationProbe()
        let read = try module.read(23)
        XCTAssertNil(read.body)
        let release = try module.release(23)
        waitFor("the package to receive the release") { module.events.count == 1 }
        XCTAssertEqual(release.status, 200)
        XCTAssertEqual(module.events.first?["event"] as? String, "released")
        XCTAssertEqual(module.events.first?["args"] as? [Bool], [false])
        XCTAssertEqual(read.status, 200)
        XCTAssertEqual(read.body?["error"] as? String, "AbortError")

        try module.send(["extension": "registration-probe", "source": "finish"])
        waitForMainQueue()
        XCTAssertEqual(read.body?["error"] as? String, "AbortError")
        XCTAssertEqual(module.events.count, 1)
    }

    func testDestroyingAfterReleasingPendingPreflightKeepsAbortError() throws {
        let module = try RegistrationProbe()
        let read = try module.read(31)
        XCTAssertNil(read.body)
        _ = try module.release(31)
        XCTAssertEqual(read.status, 200)
        XCTAssertEqual(read.body?["error"] as? String, "AbortError")
        module.close()
        waitForMainQueue()
        XCTAssertEqual(read.status, 200)
        XCTAssertEqual(read.body?["error"] as? String, "AbortError")
    }

    func testUnnumberedReleaseRunsAfterSyncPreflightAndAbortsPendingPreflight() throws {
        let module = try RegistrationProbe()
        let syncRead = try module.send([
            "extension": "registration-probe", "source": "watch",
            "admit": ["status": "sync-status", "field": "state"],
        ])
        _ = try module.send(["extension": "registration-probe", "release": "watch"])
        waitForMainQueue()
        XCTAssertEqual(syncRead.body?["watching"] as? Bool, true)
        XCTAssertEqual(module.events.compactMap { $0["event"] as? String }, ["watched", "unwatched"])

        let deferred = try module.send([
            "extension": "registration-probe", "source": "watch",
            "admit": ["status": "status", "field": "state"],
        ])
        XCTAssertNil(deferred.body)
        try module.finishOnWorker()
        _ = try module.send(["extension": "registration-probe", "release": "watch"])
        waitForMainQueue()
        XCTAssertEqual(deferred.body?["error"] as? String, "AbortError")
        XCTAssertEqual(module.events.compactMap { $0["event"] as? String }, ["watched", "unwatched", "unwatched"])

        let pendingSend = try module.send([
            "extension": "registration-probe", "send": "watch", "request": 7,
            "admit": ["status": "status", "field": "state"],
        ])
        _ = try module.send(["extension": "registration-probe", "release": "watch"])
        XCTAssertNil(pendingSend.body, "whole-source release must not abort a pending send")
        try module.send(["extension": "registration-probe", "source": "finish"])
        waitForMainQueue()
        XCTAssertEqual(pendingSend.body?["watching"] as? Bool, true)

        let numbered = try module.send([
            "extension": "registration-probe", "source": "read", "registration": 53,
            "admit": ["status": "status", "field": "state"],
        ])
        _ = try module.send(["extension": "registration-probe", "release": "read"])
        XCTAssertNil(numbered.body, "unnumbered whole-source release must not abort a numbered registration")
        try module.send(["extension": "registration-probe", "source": "finish"])
        waitForMainQueue()
        XCTAssertEqual(numbered.body?["installed"] as? Bool, true)
    }

    func testCancelOrdersWithSyncPreflightAndAbortsPendingPreflight() throws {
        let module = try RegistrationProbe()
        let syncSend = try module.send([
            "extension": "registration-probe", "send": "send-work", "request": 11,
            "admit": ["status": "sync-status", "field": "state"],
        ])
        _ = try module.send(["extension": "registration-probe", "cancel": 11])
        waitForMainQueue()
        XCTAssertEqual(syncSend.body?["started"] as? Bool, true)
        XCTAssertEqual(module.events.compactMap { $0["event"] as? String }, ["started", "cancelled"])

        let asyncSend = try module.send([
            "extension": "registration-probe", "send": "send-work", "request": 12,
            "admit": ["status": "status", "field": "state"],
        ])
        XCTAssertNil(asyncSend.body)
        _ = try module.send(["extension": "registration-probe", "cancel": 12])
        XCTAssertEqual(asyncSend.body?["error"] as? String, "AbortError")
        try module.send(["extension": "registration-probe", "source": "finish"])
        waitForMainQueue()
        XCTAssertEqual(module.events.compactMap { $0["event"] as? String }, ["started", "cancelled"])
    }

    func testCancellationMatchesTheSendsRunnerGeneration() throws {
        let module = try RegistrationProbe()
        let old = try module.send([
            "extension": "registration-probe", "send": "send-work", "request": 1,
            "admit": ["status": "status", "field": "state"],
        ], generation: 0)
        module.replace()
        let current = try module.send([
            "extension": "registration-probe", "send": "send-work", "request": 1,
        ], generation: 1)
        try module.send(["extension": "registration-probe", "cancel": 1], generation: 1)
        XCTAssertEqual(current.body?["started"] as? Bool, true)
        XCTAssertNil(old.status)
        XCTAssertEqual(module.events.compactMap { $0["event"] as? String }, ["started", "cancelled"])

        try module.send(["extension": "registration-probe", "cancel": 1], generation: 0)
        XCTAssertEqual(old.body?["error"] as? String, "AbortError")
        try module.send(["extension": "registration-probe", "source": "finish"])
        waitForMainQueue()
        XCTAssertEqual(module.events.count, 2)

        let app = try module.send(["operation": "save", "request": 1], generation: 1)
        XCTAssertEqual(app.body?["echo"] as? [String: AnyHashable], ["operation": "save", "request": 1])
    }

    func testAReleaseRemovesTheInstalledNumber() throws {
        let module = try RegistrationProbe()
        let read = try module.read(29)
        try module.send(["extension": "registration-probe", "source": "finish"])
        waitFor("the package to install the registration") { module.events.count == 1 && read.body != nil }
        XCTAssertEqual(read.body?["installed"] as? Bool, true)
        XCTAssertEqual(module.events.first?["event"] as? String, "installed")
        XCTAssertEqual(module.events.first?["registration"] as? UInt64, 29)

        let release = try module.release(29)
        waitFor("the package to remove the registration") { module.events.count == 2 }
        XCTAssertEqual(release.status, 200)
        XCTAssertEqual(module.events.last?["event"] as? String, "released")
        XCTAssertEqual(module.events.last?["registration"] as? UInt64, 29)
        XCTAssertEqual(module.events.last?["args"] as? [Bool], [true])
    }

    func testPreflightsOnEitherThreadLeaveTheActiveCallsContextAlone() throws {
        let module = try RegistrationProbe()
        for worker in [false, true] {
            let ordinary = try module.preflight()
            XCTAssertNil(ordinary.body)
            let numbered = try module.send([
                "extension": "registration-probe", "source": "interleave", "registration": 37,
                "origin": "tool", "request": 4, "args": ["worker": worker],
            ])
            if worker {
                XCTAssertNil(ordinary.body, "an off-main completion must hop onto the main queue")
                waitFor("the preflight to answer") { ordinary.body != nil }
            }
            XCTAssertEqual(ordinary.body?["main"] as? Bool, true)
            XCTAssertEqual(ordinary.body?["origin"] as? String, "device")
            XCTAssertTrue(ordinary.body?["registration"] is NSNull)
            XCTAssertTrue(ordinary.body?["request"] is NSNull)
            XCTAssertEqual(numbered.body?["registration"] as? UInt64, 37)
            XCTAssertEqual(numbered.body?["origin"] as? String, "tool")
            XCTAssertEqual(numbered.body?["request"] as? Int, 4)
        }
    }

    func testNestedPackageCallsRestoreTheOuterContext() throws {
        let module = try RegistrationProbe()
        var nested: RegistrationProbe.Answer?
        module.onEvent = { [unowned module] in
            guard module.events.last?["event"] as? String == "reenter" else { return }
            _ = try? module.send(["extension": "registration-probe", "cancel": 123])
            nested = try? module.send([
                "extension": "registration-probe", "source": "ordinary", "origin": "device", "request": 5,
            ])
        }
        let outer = try module.send([
            "extension": "registration-probe", "source": "reenter", "registration": 37,
            "origin": "tool", "request": 4,
        ])
        XCTAssertEqual(nested?.body?["main"] as? Bool, true)
        XCTAssertEqual(module.events.last?["event"] as? String, "cancelled")
        XCTAssertNil(module.events.last?["registration"])
        XCTAssertEqual(outer.body?["registration"] as? UInt64, 37)
        XCTAssertEqual(outer.body?["origin"] as? String, "tool")
        XCTAssertEqual(outer.body?["request"] as? Int, 4)
    }

    func testReplacementPreservesAnUnnumberedPreflightUntilDestruction() throws {
        let module = try RegistrationProbe()
        let replaced = try module.preflight()
        try module.finishOnWorker()
        module.replace()
        waitFor("the outgoing call to answer") { replaced.body != nil }
        XCTAssertEqual(replaced.body?["main"] as? Bool, true)

        let destroyed = try module.preflight()
        try module.finishOnWorker()
        module.close()
        waitFor("the destroyed call to answer") { destroyed.body != nil }
        XCTAssertEqual(destroyed.body?["error"] as? String, "AbortError")
    }

    func testDiscardingAStatusCallbackFailsTheReadBeforeTeardown() throws {
        let module = try RegistrationProbe()
        let read = try module.send([
            "extension": "registration-probe", "source": "read", "registration": 41,
            "admit": ["status": "discarded-status", "field": "state"],
        ])
        XCTAssertEqual(read.status, 500)
        XCTAssertTrue(module.events.isEmpty)
    }

    func testUnnumberedGroupedReleaseLeavesPendingPreflightsAlone() throws {
        let module = try RegistrationProbe()
        let pairs = [
            // `release_idle` serializes `0.10000000000000005` as `0.10000000000000003`.
            ("{\"key\":0.10000000000000003}", "{\"key\":0.10000000000000003}"),
            ("{\"key\":true}", "{\"key\":1}"),
            ("{\"key\":\"\\u00e9\"}", "{\"key\":\"e\\u0301\"}"),
            ("{\"a\":1,\"b\":true}", "{\"b\":true,\"a\":1}"),
        ]
        for (readArgs, releaseArgs) in pairs {
            let read = try module.sendJSON("""
                {"extension":"registration-probe","source":"watch","args":\(readArgs),"admit":{"status":"status","field":"state"}}
                """)
            XCTAssertNil(read.body)
            _ = try module.sendJSON("""
                {"extension":"registration-probe","release":"watch","args":\(releaseArgs)}
                """)
            XCTAssertNil(read.body, "unnumbered grouped release \(releaseArgs) must not abort \(readArgs)")
            try module.send(["extension": "registration-probe", "source": "finish"])
            waitForMainQueue()
            XCTAssertEqual(read.body?["watching"] as? Bool, true)
        }
        XCTAssertEqual(
            module.events.compactMap { $0["event"] as? String },
            Array(repeating: ["unwatched-group", "watched"], count: pairs.count).flatMap { $0 }
        )

        // Numbered reads close strictly by their registration number, even with identical args.
        let readA = try module.sendJSON("""
            {"extension":"registration-probe","source":"read","args":{"key":0.10000000000000003},"registration":41,"admit":{"status":"status","field":"state"}}
            """)
        XCTAssertNil(readA.body)
        _ = try module.sendJSON("""
            {"extension":"registration-probe","release":"read","args":{"key":0.10000000000000003},"registration":41}
            """)
        XCTAssertEqual(readA.body?["error"] as? String, "AbortError")
        try module.send(["extension": "registration-probe", "source": "finish"])
        waitForMainQueue()
        let readB = try module.sendJSON("""
            {"extension":"registration-probe","source":"read","args":{"key":0.10000000000000003},"registration":42,"admit":{"status":"status","field":"state"}}
            """)
        XCTAssertNil(readB.body)
        _ = try module.sendJSON("""
            {"extension":"registration-probe","release":"read","args":{"key":0.10000000000000003},"registration":41}
            """)
        XCTAssertNil(readB.body, "closing 41 must not abort 42")
        try module.send(["extension": "registration-probe", "source": "finish"])
        waitForMainQueue()
        XCTAssertEqual(readB.body?["installed"] as? Bool, true)
    }

    func testMainThreadGrantRunsBeforeFollowingGroupedRelease() throws {
        let module = try RegistrationProbe()
        let grouped = try module.send([
            "extension": "registration-probe", "source": "watch", "args": ["key": 1],
            "admit": ["status": "status", "field": "state"],
        ])
        XCTAssertNil(grouped.body)
        try module.send(["extension": "registration-probe", "source": "finish"])
        XCTAssertEqual(grouped.body?["watching"] as? Bool, true)
        _ = try module.send(["extension": "registration-probe", "release": "watch", "args": ["key": 1]])
        waitForMainQueue()
        XCTAssertEqual(module.events.compactMap { $0["event"] as? String }, ["watched", "unwatched-group"])

        let whole = try module.send([
            "extension": "registration-probe", "source": "watch",
            "admit": ["status": "status", "field": "state"],
        ])
        XCTAssertNil(whole.body)
        try module.send(["extension": "registration-probe", "source": "finish"])
        XCTAssertEqual(whole.body?["watching"] as? Bool, true)
        _ = try module.send(["extension": "registration-probe", "release": "watch"])
        waitForMainQueue()
        XCTAssertEqual(
            module.events.compactMap { $0["event"] as? String },
            ["watched", "unwatched-group", "watched", "unwatched"]
        )
    }

    func testMalformedRegistrationEnvelopesAreRefused() throws {
        let module = try RegistrationProbe()
        let bodies: [[String: Any]] = [
            ["source": "", "registration": 9],
            ["source": "read", "registration": 0],
            ["source": "read", "registration": UInt64(1) << 53],
            ["source": "read", "registration": true],
            ["source": "read", "registration": "9"],
            ["source": "read", "registration": 1.5],
            ["registration": 7],
            ["source": "read", "dispose": ["x"], "registration": 9],
            ["source": "read", "registration": 7, "args": []],
            ["source": "read", "registration": 7, "args": NSNull()],
            ["source": "read", "registration": 7, "args": "bad"],
            ["source": "read", "registration": 7, "args": 1],
            ["source": "read", "registration": 7, "args": true],
            ["release": "read", "registration": 9],
            ["release": "read", "args": [:], "foreground": false, "registration": 9],
            ["send": "ordinary", "registration": 9],
        ]
        for var body in bodies {
            body["extension"] = "registration-probe"
            let answer = try module.send(body)
            XCTAssertEqual(answer.status, 600)
            XCTAssertEqual(answer.body?["error"] as? String, "TypeError")
        }
        XCTAssertTrue(module.events.isEmpty)
    }

    func testHostReplacementResetsRegistrationsButAppPayloadsDoNot() throws {
        let module = try RegistrationProbe()
        let first = try module.read(1)
        let app = try module.send(["exact:replace-registrations": true])
        XCTAssertEqual(app.body?["echo"] as? [String: Bool], ["exact:replace-registrations": true])
        try module.send(["extension": "registration-probe", "source": "finish"])
        waitFor("the registration to install after the app's request") { first.body != nil }
        XCTAssertEqual(first.body?["installed"] as? Bool, true)
        try module.release(1)

        var outgoing: [RegistrationProbe.Answer] = []
        for number: UInt64 in 2...66 {
            outgoing.append(try module.read(number))
            module.replace()
            try module.send(["extension": "registration-probe", "source": "finish"])
        }
        waitFor("all replaced registrations to answer") { outgoing.allSatisfy { $0.body != nil } }
        XCTAssertEqual(outgoing.compactMap { $0.body?["error"] as? String }, Array(repeating: "AbortError", count: 65))
        XCTAssertEqual(module.events.count, 2)
    }

    func testPermissionPreflightRequiresRecognizedNonPromptingStatus() throws {
        let module = try RegistrationProbe()
        let refused: [([String: Any], String)] = [
            ([:], "state"),
            (["other": "granted"], "state"),
            (["state": NSNull()], "state"),
            (["state": 1], "state"),
            (["state": ""], "state"),
            (["state": "prompt"], "state"),
            (["state": "unknown"], "state"),
            (["state": "undetermined"], "state"),
            (["error": "NotSupportedError", "state": "granted"], "state"),
            (["android": [:]], "android.notifications"),
        ]
        for (payload, field) in refused {
            try module.send(["extension": "registration-probe", "source": "set-status", "args": payload])
            let answer = try module.send([
                "extension": "registration-probe", "source": "ordinary",
                "admit": ["status": "probe-status", "field": field, "denied": "NotAllowedError"],
            ])
            XCTAssertEqual(answer.body?["error"] as? String, "NotAllowedError", "must refuse \(payload) for \(field)")
            XCTAssertEqual(answer.body?["message"] as? String, "person-required", "must refuse \(payload) for \(field)")
        }

        let admitted: [([String: Any], String)] = [
            (["state": "granted"], "state"),
            (["state": "denied"], "state"),
            (["state": "limited"], "state"),
            (["access": "full"], "access"),
            (["access": "write-only"], "access"),
            (["state": "restricted"], "state"),
            (["android": ["notifications": "granted"]], "android.notifications"),
        ]
        for (payload, field) in admitted {
            try module.send(["extension": "registration-probe", "source": "set-status", "args": payload])
            let answer = try module.send([
                "extension": "registration-probe", "source": "ordinary",
                "admit": ["status": "probe-status", "field": field, "denied": "NotAllowedError"],
            ])
            XCTAssertNil(answer.body?["error"], "must admit \(payload) for \(field): \(String(describing: answer.body))")
            XCTAssertEqual(answer.body?["main"] as? Bool, true)
        }
    }

    func testCAbiVersionCoversFiveArgumentAppLaterCallback() {
        XCTAssertGreaterThanOrEqual(EXACT_ABI_VERSION, 25)
        var recorded: UInt64 = 0
        let callback: ExactAppLaterFn = { ctx, _, _, _, generation in
            ctx?.assumingMemoryBound(to: UInt64.self).pointee = generation
        }
        withUnsafeMutablePointer(to: &recorded) { pointer in
            callback(UnsafeMutableRawPointer(pointer), nil, 0, nil, 42)
        }
        XCTAssertEqual(recorded, 42)
    }
}

/// Drives the composed library through the host-facing table in NativeModule.swift.
private final class RegistrationProbe {
    final class Answer {
        var status: UInt32?
        var body: [String: Any]?
    }

    private typealias Changed = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32) -> Void
    private typealias Now = @convention(c) (UnsafeMutableRawPointer?) -> Double
    private typealias Create = @convention(c) (UnsafePointer<UInt8>?, UInt32, UnsafeMutableRawPointer?, Changed?, Now?, UnsafeMutablePointer<UInt8>?, UInt32) -> UnsafeMutableRawPointer?
    private typealias Destroy = @convention(c) (UnsafeMutableRawPointer?) -> Void
    private typealias Reply = @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafePointer<UInt8>?, Int) -> Void
    private typealias Later = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int, UnsafeMutableRawPointer?, Reply?) -> Void
    private typealias LaterGen = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int, UInt64, UnsafeMutableRawPointer?, Reply?) -> Void

    private let destroy: Destroy
    private let later: Later
    private let laterGen: LaterGen
    private var instance: UnsafeMutableRawPointer?
    private(set) var events: [[String: Any]] = []
    var onEvent: (() -> Void)?

    init() throws {
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_PACKAGE_REGISTRATION_MODULE"])
        guard let library = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            throw NSError(domain: "RegistrationProbe", code: 1, userInfo: [NSLocalizedDescriptionKey: String(cString: dlerror())])
        }
        let symbol = try XCTUnwrap(dlsym(library, "exact_native_abi"))
        let table = unsafeBitCast(symbol, to: (@convention(c) () -> UnsafeRawPointer).self)()
        let size = table.load(fromByteOffset: 4, as: UInt32.self)
        XCTAssertGreaterThanOrEqual(size, 280)
        let create = table.load(fromByteOffset: 72, as: Create.self)
        destroy = table.load(fromByteOffset: 80, as: Destroy.self)
        later = table.load(fromByteOffset: 88, as: Later.self)
        laterGen = table.load(fromByteOffset: 272, as: LaterGen.self)
        let config = Array("{}".utf8)
        instance = try config.withUnsafeBufferPointer { buffer in
            try XCTUnwrap(create(buffer.baseAddress, UInt32(buffer.count), Unmanaged.passUnretained(self).toOpaque(), { host, bytes, count in
                guard let host, let bytes else { return }
                let topic = String(decoding: UnsafeBufferPointer(start: bytes, count: Int(count)), as: UTF8.self)
                let prefix = "exact-event:"
                guard topic.hasPrefix(prefix),
                      let event = try? JSONSerialization.jsonObject(with: Data(topic.dropFirst(prefix.count).utf8)) as? [String: Any] else { return }
                let probe = Unmanaged<RegistrationProbe>.fromOpaque(host).takeUnretainedValue()
                probe.events.append(event)
                probe.onEvent?()
            }, { _ in 0 }, nil, 0))
        }
    }

    deinit { if let instance { destroy(instance) } }

    func close() {
        guard let instance else { return }
        self.instance = nil
        destroy(instance)
    }

    @discardableResult
    func send(_ body: [String: Any], generation: UInt64? = nil) throws -> Answer {
        let data = try JSONSerialization.data(withJSONObject: body)
        return sendData(data, generation: generation)
    }

    @discardableResult
    func sendJSON(_ json: String, generation: UInt64? = nil) throws -> Answer {
        sendData(Data(json.utf8), generation: generation)
    }

    private func sendData(_ data: Data, generation: UInt64?) -> Answer {
        let answer = Answer()
        let onReply: Reply = { ctx, status, bytes, count in
            guard let ctx else { return }
            let answer = Unmanaged<Answer>.fromOpaque(ctx).takeRetainedValue()
            answer.status = status
            if let bytes { answer.body = try? JSONSerialization.jsonObject(with: Data(bytes: bytes, count: count)) as? [String: Any] }
        }
        data.withUnsafeBytes { buffer in
            let base = buffer.bindMemory(to: UInt8.self).baseAddress
            let ctx = Unmanaged.passRetained(answer).toOpaque()
            if let generation {
                laterGen(instance, base, data.count, generation, ctx, onReply)
            } else {
                later(instance, base, data.count, ctx, onReply)
            }
        }
        return answer
    }

    func read(_ number: UInt64) throws -> Answer {
        try send([
            "extension": "registration-probe", "source": "read", "registration": number,
            "admit": ["status": "status", "field": "state"],
        ])
    }

    func preflight() throws -> Answer {
        try send([
            "extension": "registration-probe", "source": "ordinary",
            "admit": ["status": "status", "field": "state"],
        ])
    }

    func finishOnWorker() throws {
        try send(["extension": "registration-probe", "source": "finish", "args": ["worker": true]])
    }

    @discardableResult
    func release(_ number: UInt64) throws -> Answer {
        try send(["extension": "registration-probe", "release": "read", "args": [:], "registration": number])
    }

    func replace() { later(instance, nil, 0, nil, nil) }
}
