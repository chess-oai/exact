#if os(iOS) || os(macOS)
#if os(iOS)
import UIKit
#else
import AppKit
#endif
import XCTest
@testable import ExactKit

/// Spy web host proving `op: "layout", targets` never invokes `WebHosting.tree`
/// (which requests iframe guest outlines and pumps `RunLoop.main`).
private final class SpyWebViews: WebHosting {
    let inner = NoWebViews()
    var treeCalls = 0
    var session: ExactSession? {
        get { inner.session }
        set { inner.session = newValue }
    }
    var status: String { inner.status }
    func create(owner: NodeView) -> ExactWebPlatformView? { inner.create(owner: owner) }
    func update(_ owner: NodeView) { inner.update(owner) }
    func obscure(_ owner: NodeView, top: CGFloat, left: CGFloat, bottom: CGFloat, right: CGFloat, configuration: UInt64?) {
        inner.obscure(owner, top: top, left: left, bottom: bottom, right: right, configuration: configuration)
    }
    func reloadDocument(_ owner: NodeView) { inner.reloadDocument(owner) }
    func destroy(id: UInt32) { inner.destroy(id: id) }
    func hatched(_ id: UInt32) { inner.hatched(id) }
    func hasFrame(_ target: String) -> Bool { inner.hasFrame(target) }
    func command(_ name: String, _ args: [Any]) { inner.command(name, args) }
    func postMessage(_ target: String, _ text: String) { inner.postMessage(target, text) }
    func endSession() { inner.endSession() }
    func snapshots() -> [UInt32: ExactWebImage] { inner.snapshots() }
    func answered(_ reply: [String: Any], request: [String: Any]) -> Bool { inner.answered(reply, request: request) }
    func tree(_ line: String) -> [String: Any] {
        treeCalls += 1
        return inner.tree(line)
    }
    func tap(_ owner: NodeView, request values: [String: Any], at: [Double]) -> [String: Any] {
        inner.tap(owner, request: values, at: at)
    }
    func type(_ owner: NodeView, request values: [String: Any]) -> [String: Any] {
        inner.type(owner, request: values)
    }
}

/// Agent reply JSON encoding and #3195 reproduction: a child passing behind the
/// eye of a `perspective` box must never break JSON serialization of replies.
final class AgentReplyTests: XCTestCase {
    #if os(iOS)
    private var windows: [UIWindow] = []
    #else
    private var windows: [NSWindow] = []
    #endif

    override func tearDown() { MainActor.assumeIsolated {
        #if os(macOS)
        for window in windows { window.close() }
        #endif
        windows.removeAll()
    } }

    private func decode(_ data: Data) throws -> [String: Any] {
        try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    private func nonFiniteReport(in reply: [String: Any]) throws -> (paths: [[Any]], more: Int, counts: [String: Int]) {
        let diag = try XCTUnwrap(reply[Agent.nonFiniteKey] as? [String: Any])
        XCTAssertEqual(diag["reason"] as? String, Agent.nonFiniteReason)
        let list = try XCTUnwrap(diag["paths"] as? [[Any]])
        let more = try XCTUnwrap(diag["more"] as? Int)
        let counts = try XCTUnwrap(diag["counts"] as? [String: Int])
        return (list, more, counts)
    }

    private func pathStrings(_ paths: [[Any]]) -> [String] {
        paths.map { $0.map { "\($0)" }.joined(separator: ".") }
    }

    @MainActor
    private func boot(_ key: String) throws -> (ExactSession, Agent, [String: Int]) {
        // Each session boots on an empty fault table, whatever `EXACT_AGENT_FAIL_FETCH` the launch names.
        let launchFaults = getenv("EXACT_AGENT_FAIL_FETCH").map { String(cString: $0) }
        unsetenv("EXACT_AGENT_FAIL_FETCH")
        defer { if let launchFaults { setenv("EXACT_AGENT_FAIL_FETCH", launchFaults, 1) } }
        let session = ExactApp.shared.makeSession(label: "agent-reply-\(key)")
        let plan = try fixturePlan(key)
        let size = CGSize(width: 390, height: 844)
        #if os(iOS)
        let window = UIWindow(frame: CGRect(origin: .zero, size: size))
        session.presenter.viewport.frame = window.bounds
        window.addSubview(session.presenter.viewport)
        window.makeKeyAndVisible()
        windows.append(window)
        #else
        _ = NSApplication.shared
        let window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = ExactView(session: session)
        windows.append(window)
        #endif
        XCTAssertNil(session.boot(plan: plan, size: size).error)
        #if os(iOS)
        window.layoutIfNeeded()
        #else
        window.orderFront(nil)
        session.presenter.viewport.layoutSubtreeIfNeeded()
        #endif
        let treeData = Data(session.agent("{\"op\":\"tree\"}").utf8)
        let tree = try decode(treeData)
        let nodes = try XCTUnwrap(tree["nodes"] as? [[String: Any]])
        var ids: [String: Int] = [:]
        for node in nodes {
            if let id = node["id"] as? Int, let testId = (node["props"] as? [String: Any])?["testId"] as? String {
                ids[testId] = id
            }
        }
        return (session, Agent(session: session), ids)
    }

    @MainActor
    private func dispatch(_ agent: Agent, _ req: [String: Any], line raw: String? = nil) throws -> [String: Any] {
        let op = try XCTUnwrap(req["op"] as? String)
        let reqData = try JSONSerialization.data(withJSONObject: req)
        let line = raw ?? String(decoding: reqData, as: UTF8.self)
        let pipe = Pipe()
        let saved = Agent.out
        Agent.out = pipe.fileHandleForWriting
        defer { Agent.out = saved }
        agent.handle(op: op, req, line: line)
        try pipe.fileHandleForWriting.close()
        let emitted = try XCTUnwrap(pipe.fileHandleForReading.readToEnd())
        let text = String(decoding: emitted, as: UTF8.self)
        XCTAssertTrue(text.hasSuffix("\n"), "reply for \(op) must end with newline")
        return try decode(Data(text.trimmingCharacters(in: .newlines).utf8))
    }

    func testEncodeReplySanitizesNonFiniteAndPreservesValidLargeNumbers() throws {
        let inf = CGRect.infinite
        let below = InspectionValue.unavailableMagnitude.nextDown
        let reply: [String: Any] = [
            "topNaN": Double.nan, "topPosInf": Double.infinity, "topNegInf": -Double.infinity,
            "topInfX": Agent.r2(inf.minX), "topInfW": Agent.r2(inf.width), "topNegThreshold": Agent.r2(-CGFloat(InspectionValue.unavailableMagnitude)),
            "nested": [
                "doubleNaN": Double.nan, "doublePosInf": Double.infinity, "doubleNegInf": -Double.infinity,
                "floatNaN": Float.nan, "floatInf": Float.infinity, "cgInfY": Agent.r2(inf.minY), "cgInfH": Agent.r2(inf.height),
                "nsNaN": NSNumber(value: Double.nan), "nsPosInf": NSNumber(value: Double.infinity),
                "nsNegInf": NSNumber(value: -Double.infinity), "nsInf": NSNumber(value: InspectionValue.r2(inf.width)),
                "decNaN": Decimal.nan, "nsDecNaN": NSDecimalNumber.notANumber,
            ] as [String: Any],
            "arr": [1.5, Double.nan, Double.infinity, -Double.infinity, Agent.r2(inf.minX), Agent.r2(inf.width)] as [Any],
            "nodes": [["id": 12, "space": ["viewport": InspectionGeometry.rect(inf)]] as [String: Any]],
            "okBoolTrue": true, "okBoolFalse": false, "okNSBool": NSNumber(value: true),
            "okInt": 42, "okNegInt": -7, "okZero": 0.0, "okBelow": below, "okNegBelow": -below,
            "okLarge": 1e308, "okNegLarge": -1e308,
            "okString": "NaN", "okNull": NSNull(),
        ]
        XCTAssertFalse(InspectionValue.isFiniteCoordinate(inf.minX))
        XCTAssertFalse(InspectionValue.isFiniteCoordinate(inf.width))
        XCTAssertTrue(InspectionValue.isFiniteCoordinate(42))

        let data = try XCTUnwrap(Agent.encodeReply(reply))
        let decoded = try decode(data)

        for key in ["topNaN", "topPosInf", "topNegInf", "topInfX", "topInfW", "topNegThreshold"] {
            XCTAssertTrue(decoded[key] is NSNull, "\(key) must encode as null")
        }
        let nested = try XCTUnwrap(decoded["nested"] as? [String: Any])
        for key in ["doubleNaN", "doublePosInf", "doubleNegInf", "floatNaN", "floatInf", "cgInfY", "cgInfH", "nsNaN", "nsPosInf", "nsNegInf", "nsInf", "decNaN", "nsDecNaN"] {
            XCTAssertTrue(nested[key] is NSNull, "nested.\(key) must encode as null")
        }
        let arr = try XCTUnwrap(decoded["arr"] as? [Any])
        XCTAssertEqual(arr.count, 6)
        XCTAssertEqual(arr[0] as? Double, 1.5)
        for index in 1..<6 { XCTAssertTrue(arr[index] is NSNull, "arr[\(index)] must encode as null") }

        let nodes = try XCTUnwrap(decoded["nodes"] as? [[String: Any]])
        let viewport = try XCTUnwrap((nodes[0]["space"] as? [String: Any])?["viewport"] as? [String: Any])
        for axis in ["x", "y", "w", "h"] { XCTAssertTrue(viewport[axis] is NSNull) }

        XCTAssertEqual(decoded["okBoolTrue"] as? Bool, true)
        XCTAssertEqual(decoded["okBoolFalse"] as? Bool, false)
        XCTAssertEqual(decoded["okNSBool"] as? Bool, true)
        XCTAssertEqual(decoded["okInt"] as? Int, 42)
        XCTAssertEqual(decoded["okNegInt"] as? Int, -7)
        XCTAssertEqual(decoded["okZero"] as? Double, 0.0)
        XCTAssertEqual(decoded["okBelow"] as? Double, below)
        XCTAssertEqual(decoded["okNegBelow"] as? Double, -below)
        XCTAssertEqual(decoded["okLarge"] as? Double, 1e308)
        XCTAssertEqual(decoded["okNegLarge"] as? Double, -1e308)
        XCTAssertEqual(decoded["okString"] as? String, "NaN")
        XCTAssertTrue(decoded["okNull"] is NSNull)

        let report = try nonFiniteReport(in: decoded)
        XCTAssertEqual(report.more, 0)
        XCTAssertEqual(report.counts, [
            "arr": 5, "nested": 13, "nodes": 4,
            "topInfW": 1, "topInfX": 1, "topNaN": 1, "topNegInf": 1, "topNegThreshold": 1, "topPosInf": 1,
        ])
        let expected = [
            "arr.1", "arr.2", "arr.3", "arr.4", "arr.5",
            "nested.cgInfH", "nested.cgInfY", "nested.decNaN", "nested.doubleNaN", "nested.doubleNegInf", "nested.doublePosInf",
            "nested.floatInf", "nested.floatNaN", "nested.nsDecNaN", "nested.nsInf", "nested.nsNaN", "nested.nsNegInf", "nested.nsPosInf",
            "nodes.0.space.viewport.h", "nodes.0.space.viewport.w", "nodes.0.space.viewport.x", "nodes.0.space.viewport.y",
            "topInfW", "topInfX", "topNaN", "topNegInf", "topNegThreshold", "topPosInf",
        ]
        XCTAssertEqual(pathStrings(report.paths), expected)

        // Existing top-level `"unavailable"` flags are preserved alongside `"nonFinite"` diagnostics.
        let flaggedBool = try decode(try XCTUnwrap(Agent.encodeReply(["unavailable": true, "box": ["x": Double.nan, "y": 10]])))
        XCTAssertEqual(flaggedBool["unavailable"] as? Bool, true)
        XCTAssertTrue((flaggedBool["box"] as? [String: Any])?["x"] is NSNull)
        XCTAssertEqual((flaggedBool["box"] as? [String: Any])?["y"] as? Int, 10)
        let flaggedBoolReport = try nonFiniteReport(in: flaggedBool)
        XCTAssertEqual(pathStrings(flaggedBoolReport.paths), ["box.x"])
        XCTAssertEqual(flaggedBoolReport.more, 0)
        XCTAssertEqual(flaggedBoolReport.counts, ["box": 1])

        let flaggedString = try decode(try XCTUnwrap(Agent.encodeReply(["unavailable": "no pixels", "box": ["w": Double.infinity]])))
        XCTAssertEqual(flaggedString["unavailable"] as? String, "no pixels")
        XCTAssertTrue((flaggedString["box"] as? [String: Any])?["w"] is NSNull)
        XCTAssertEqual(pathStrings(try nonFiniteReport(in: flaggedString).paths), ["box.w"])

        // Clean replies — including valid large finite numbers — pass untouched to Foundation and stay byte-identical.
        let clean: [String: Any] = [
            "clock": 0, "epoch": 3, "viewport": ["w": 390, "h": 844],
            "nodes": [
                ["id": 1, "x": 60, "y": 80, "w": 98, "h": 131, "visible": true, "note": NSNull()],
                ["id": 2, "x": 60.25, "y": 211.5, "w": 120, "h": 44, "visible": false],
            ],
            "published": ["limit": 1e308],
            "tags": ["a", "b"],
        ]
        let direct = try JSONSerialization.data(withJSONObject: clean)
        let encodedClean = try XCTUnwrap(Agent.encodeReply(clean))
        XCTAssertEqual(encodedClean, direct)
        XCTAssertNil(try decode(encodedClean)[Agent.nonFiniteKey])
    }

    func testEncodeReplyPreservesDeepNestingDistinctNSStringKeysAndRejectsInvalid() throws {
        // Clean nesting beyond Foundation's 512-container reader limit stays byte-identical to Foundation's writer.
        for depth in [128, 511, 512, 600] {
            var clean: [String: Any] = ["leaf": 42]
            for _ in 0..<depth { clean = ["child": clean] }
            let direct = try JSONSerialization.data(withJSONObject: clean)
            let encoded = try XCTUnwrap(Agent.encodeReply(clean), "clean nesting at \(depth + 1) containers must encode")
            XCTAssertEqual(encoded, direct, "clean nesting at \(depth + 1) containers must be byte-identical to Foundation")

            var dirty: [String: Any] = ["leaf": Agent.r2(CGRect.infinite.width)]
            for _ in 0..<depth { dirty = ["child": dirty] }
            let dirtyData = try XCTUnwrap(Agent.encodeReply(dirty), "dirty nesting at \(depth + 1) containers must sanitize")
            let text = String(decoding: dirtyData, as: UTF8.self)
            XCTAssertTrue(text.contains("\"leaf\":null"), "dirty leaf at depth \(depth + 1) must encode as null")
            XCTAssertTrue(text.contains("\"counts\":{\"child\":1}"), "dirty nesting at depth \(depth + 1) must record top-level count")
        }

        // Nested NSDictionary with canonically equivalent NSString keys (`\u00e9` vs `e\u0301`) keeps both keys distinct
        // during both scanning and sanitization (never merging through Swift String equality).
        let composed = "\u{00e9}" as NSString
        let decomposed = "e\u{0301}" as NSString
        let dirtyKeys = NSMutableDictionary()
        dirtyKeys.setObject(NSNumber(value: Double.infinity), forKey: composed)
        dirtyKeys.setObject(NSNumber(value: 2), forKey: decomposed)
        let dirtyKeysData = try XCTUnwrap(Agent.encodeReply(["labels": dirtyKeys]))
        let dirtyKeysText = String(decoding: dirtyKeysData, as: UTF8.self)
        XCTAssertTrue(dirtyKeysText.contains("\"\u{00e9}\":null"), "non-finite value under composed key must become null: \(dirtyKeysText)")
        XCTAssertTrue(dirtyKeysText.contains("\"e\u{0301}\":2"), "sibling decomposed key must survive: \(dirtyKeysText)")

        let cleanKeys = NSMutableDictionary()
        cleanKeys.setObject(NSNumber(value: 1e308), forKey: composed)
        cleanKeys.setObject(NSNumber(value: 2), forKey: decomposed)
        let withSiblingNaN = try XCTUnwrap(Agent.encodeReply(["labels": cleanKeys, "bad": Double.nan]))
        let siblingText = String(decoding: withSiblingNaN, as: UTF8.self)
        XCTAssertTrue(siblingText.contains("\"\u{00e9}\":1e+308"), "valid large finite value under composed key must survive: \(siblingText)")
        XCTAssertTrue(siblingText.contains("\"e\u{0301}\":2"), "decomposed key must survive separate sanitization: \(siblingText)")
        XCTAssertTrue(siblingText.contains("\"bad\":null"))

        // Shared DAG sub-containers encode cleanly, while reference cycles and invalid JSON types return nil.
        let shared = NSMutableDictionary(dictionary: ["ok": 1])
        XCTAssertNotNil(Agent.encodeReply(["a": shared, "b": shared]))
        let cyclic = NSMutableDictionary()
        cyclic.setObject(cyclic, forKey: "self" as NSString)
        XCTAssertNil(Agent.encodeReply(["loop": cyclic]))
        XCTAssertNil(Agent.encodeReply(["when": Date()]))
        XCTAssertNil(Agent.encodeReply(["url": URL(string: "https://example.com")!, "bad": Double.nan]))
        XCTAssertNil(Agent.encodeReply(["intKeys": [1: "a"] as [Int: Any]]))
    }

    func testEncodeReplyBoundsNonFinitePathsAndHatchDiagnosticsFit() throws {
        let total = Agent.nonFinitePathLimit + 7
        let reply: [String: Any] = ["values": Array(repeating: Double.nan, count: total)]
        let data = try XCTUnwrap(Agent.encodeReply(reply))
        let decoded = try decode(data)
        let values = try XCTUnwrap(decoded["values"] as? [Any])
        XCTAssertEqual(values.count, total)
        XCTAssertTrue(values.allSatisfy { $0 is NSNull })
        let report = try nonFiniteReport(in: decoded)
        XCTAssertEqual(report.paths.count, Agent.nonFinitePathLimit)
        XCTAssertEqual(report.more, 7)
        XCTAssertEqual(report.counts, ["values": total])
        XCTAssertEqual(report.paths.first?.map { "\($0)" }, ["values", "0"])
        XCTAssertEqual(report.paths.last?.map { "\($0)" }, ["values", "\(Agent.nonFinitePathLimit - 1)"])

        // 17 unprojectable nodes alongside ordinary statusBar nulls record counts strictly under `nodes`.
        let layoutLike: [String: Any] = [
            "nodes": (0..<17).map { i in
                ["id": i + 1, "x": Agent.r2(CGRect.infinite.minX), "y": Agent.r2(CGRect.infinite.minY),
                 "w": Agent.r2(CGRect.infinite.width), "h": Agent.r2(CGRect.infinite.height)] as [String: Any]
            },
            "statusBar": ["style": "default", "source": NSNull(), "hidden": false, "hiddenSource": NSNull()] as [String: Any],
        ]
        let layoutReport = try nonFiniteReport(in: try decode(try XCTUnwrap(Agent.encodeReply(layoutLike))))
        XCTAssertEqual(layoutReport.paths.count, Agent.nonFinitePathLimit)
        XCTAssertEqual(layoutReport.more, 4)
        XCTAssertEqual(layoutReport.counts, ["nodes": 68])

        // Valid published hatch snapshots (including large finite numbers like 1e308) stay byte-identical to Foundation.
        let diag = HatchDiagnostics()
        _ = diag.record(kind: 5, node: 0, scope: "module", name: "limits", value: 0, text: Data("{\"limit\":1e308}".utf8))
        let stateReply = diag.state(words: [:])
        let stateDirect = try JSONSerialization.data(withJSONObject: stateReply)
        let stateEncoded = try XCTUnwrap(Agent.encodeReply(stateReply))
        XCTAssertEqual(stateEncoded, stateDirect)
        let stateDecoded = try decode(stateEncoded)
        XCTAssertNil(stateDecoded[Agent.nonFiniteKey])
        let scopes = try XCTUnwrap(stateDecoded["scopes"] as? [String: Any])
        let moduleScope = try XCTUnwrap(scopes["module"] as? [String: Any])
        let published = try XCTUnwrap(moduleScope["published"] as? [String: Any])
        let limits = try XCTUnwrap(published["limits"] as? [String: Any])
        XCTAssertEqual(limits["limit"] as? Double, 1e308)

        // `perf hatches` whose summed timing overflows to +infinity sanitizes only `sum`, preserving finite `max`/`p50`/`p95`.
        _ = diag.record(kind: 2, node: 0, scope: "module", name: "huge", value: 1e308, text: Data())
        _ = diag.record(kind: 2, node: 0, scope: "module", name: "huge", value: 1e308, text: Data())
        let hatchReply = diag.perf(tags: ["clock": 0])
        let hatchData = try XCTUnwrap(Agent.encodeReply(hatchReply))
        let hatchDecoded = try decode(hatchData)
        let timings = try XCTUnwrap((hatchDecoded["timings"] as? [String: Any])?["module"] as? [String: Any])
        let huge = try XCTUnwrap(timings["huge"] as? [String: Any])
        XCTAssertTrue(huge["sum"] is NSNull, "overflowed sum must encode as null: \(huge)")
        XCTAssertEqual(huge["max"] as? Double, 1e308)
        XCTAssertEqual(huge["p50"] as? Double, 1e308)
        XCTAssertEqual(huge["p95"] as? Double, 1e308)
        XCTAssertEqual(pathStrings(try nonFiniteReport(in: hatchDecoded).paths), ["timings.module.huge.sum"])
    }

    @MainActor
    func testAgentReplyPipeAndAttachRawUseSharedEncoder() throws {
        let pipe = Pipe()
        let saved = Agent.out
        Agent.out = pipe.fileHandleForWriting
        defer { Agent.out = saved }
        Agent.reply(["x": Double.nan, "w": Agent.r2(CGRect.infinite.width), "ok": 3])
        try pipe.fileHandleForWriting.close()
        let emitted = try XCTUnwrap(pipe.fileHandleForReading.readToEnd())
        let decoded = try decode(Data(String(decoding: emitted, as: UTF8.self).trimmingCharacters(in: .newlines).utf8))
        XCTAssertTrue(decoded["x"] is NSNull)
        XCTAssertTrue(decoded["w"] is NSNull)
        XCTAssertEqual(decoded["ok"] as? Int, 3)
        let report = try nonFiniteReport(in: decoded)
        XCTAssertEqual(pathStrings(report.paths), ["w", "x"])
        XCTAssertEqual(report.more, 0)

        #if EXACT_ATTACH
        let raw = AttachRequest.raw(7, ["x": Double.infinity, "ok": 9])
        let attachDecoded = try decode(Data(raw.utf8))
        XCTAssertEqual(attachDecoded["request"] as? Int, 7)
        XCTAssertTrue(attachDecoded["x"] is NSNull)
        XCTAssertEqual(attachDecoded["ok"] as? Int, 9)
        let attachReport = try nonFiniteReport(in: attachDecoded)
        XCTAssertEqual(pathStrings(attachReport.paths), ["x"])
        XCTAssertEqual(attachReport.more, 0)
        #endif
    }

    @MainActor
    func testPerspectiveChildBehindEyeEndToEnd() throws {
        let (behindSession, behindAgent, behindIds) = try boot("AGENT_PERSPECTIVE_BEHIND")
        defer { behindSession.destroy() }
        let (plainSession, plainAgent, plainIds) = try boot("AGENT_PERSPECTIVE_PLAIN")
        defer { plainSession.destroy() }

        let eyeId = try XCTUnwrap(behindIds["eye"])
        let wideId = try XCTUnwrap(behindIds["wide"])
        let siblingId = try XCTUnwrap(behindIds["sibling"])

        let tree = try dispatch(behindAgent, ["op": "tree"])
        XCTAssertNil(tree["error"])
        XCTAssertNil(tree[Agent.nonFiniteKey])
        let treeNodes = try XCTUnwrap(tree["nodes"] as? [[String: Any]])
        XCTAssertTrue(treeNodes.contains { ($0["id"] as? Int) == eyeId })
        XCTAssertTrue(treeNodes.contains { ($0["id"] as? Int) == wideId })

        let behindLayout = try dispatch(behindAgent, ["op": "layout"])
        let plainLayout = try dispatch(plainAgent, ["op": "layout"])
        XCTAssertNil(behindLayout["error"])
        XCTAssertNil(plainLayout["error"])
        XCTAssertNil(plainLayout[Agent.nonFiniteKey])

        let layoutReport = try nonFiniteReport(in: behindLayout)
        XCTAssertFalse(layoutReport.paths.isEmpty)
        XCTAssertEqual(layoutReport.more, 0)

        let behindNodes = try XCTUnwrap(behindLayout["nodes"] as? [[String: Any]])
        let plainNodes = try XCTUnwrap(plainLayout["nodes"] as? [[String: Any]])
        let behindById = Dictionary(uniqueKeysWithValues: behindNodes.compactMap { n in (n["id"] as? Int).map { ($0, n) } })
        let plainById = Dictionary(uniqueKeysWithValues: plainNodes.compactMap { n in (n["id"] as? Int).map { ($0, n) } })

        let eyeRow = try XCTUnwrap(behindById[eyeId])
        for axis in ["x", "y", "w", "h"] { XCTAssertTrue(eyeRow[axis] is NSNull, "eye.\(axis) must be null in layout") }
        #if os(iOS)
        let wideRow = try XCTUnwrap(behindById[wideId])
        for axis in ["x", "y", "w", "h"] { XCTAssertTrue(wideRow[axis] is NSNull, "wide.\(axis) must be null in iOS layout") }
        #endif

        for testId in ["root", "col", "stage", "spine", "sibling"] {
            let bNode = try XCTUnwrap(behindById[try XCTUnwrap(behindIds[testId])])
            let pNode = try XCTUnwrap(plainById[try XCTUnwrap(plainIds[testId])])
            for axis in ["x", "y", "w", "h"] {
                let bVal = try XCTUnwrap(bNode[axis] as? Double, "\(testId).\(axis) missing in behind layout")
                let pVal = try XCTUnwrap(pNode[axis] as? Double, "\(testId).\(axis) missing in plain layout")
                XCTAssertEqual(bVal, pVal, accuracy: 0.01, "\(testId).\(axis) changed with perspective child present")
            }
        }

        let eyeDetail = try dispatch(behindAgent, ["op": "layout", "id": eyeId])
        XCTAssertNil(eyeDetail["error"])
        let eyeViewport = try XCTUnwrap(((eyeDetail["node"] as? [String: Any])?["space"] as? [String: Any])?["viewport"] as? [String: Any])
        for axis in ["x", "y", "w", "h"] { XCTAssertTrue(eyeViewport[axis] is NSNull) }
        XCTAssertFalse(try nonFiniteReport(in: eyeDetail).paths.isEmpty)

        #if os(iOS)
        let wideDetail = try dispatch(behindAgent, ["op": "layout", "id": wideId])
        XCTAssertNil(wideDetail["error"])
        let wideViewport = try XCTUnwrap(((wideDetail["node"] as? [String: Any])?["space"] as? [String: Any])?["viewport"] as? [String: Any])
        for axis in ["x", "y", "w", "h"] { XCTAssertTrue(wideViewport[axis] is NSNull) }

        let boxes = try dispatch(behindAgent, ["op": "boxes"])
        XCTAssertNil(boxes["error"])
        let scale = try XCTUnwrap(boxes["scale"] as? Int)
        XCTAssertGreaterThanOrEqual(scale, 1)
        let boxMap = try XCTUnwrap(boxes["boxes"] as? [String: [Any]])
        for id in [wideId, eyeId] {
            let rect = try XCTUnwrap(boxMap["\(id)"])
            XCTAssertEqual(rect.count, 4)
            XCTAssertTrue(rect.allSatisfy { $0 is NSNull }, "boxes[\(id)] must encode as [null, null, null, null]")
        }
        let siblingRect = try XCTUnwrap(boxMap["\(siblingId)"] as? [Double])
        XCTAssertEqual(siblingRect.count, 4)
        XCTAssertTrue(siblingRect.allSatisfy(\.isFinite))
        let originMap = try XCTUnwrap(boxes["origins"] as? [String: [Double]])
        let siblingOrigin = try XCTUnwrap(originMap["\(siblingId)"])
        XCTAssertEqual(siblingOrigin.count, 2)
        XCTAssertTrue(siblingOrigin.allSatisfy(\.isFinite))
        let sizes = try XCTUnwrap(boxes["sizes"] as? [String: [Double]])
        XCTAssertEqual(sizes["\(siblingId)"]?.count, 2)
        let spaceMap = try XCTUnwrap(boxes["spaces"] as? [String: Int])
        XCTAssertEqual(Set(spaceMap.keys), Set(boxMap.keys))
        XCTAssertTrue(spaceMap.values.allSatisfy { $0 > 0 })
        let spaceOwnerMap = try XCTUnwrap(boxes["spaceOwners"] as? [String: Any])
        XCTAssertEqual(Set(spaceOwnerMap.keys), Set(spaceMap.values.map(String.init)))
        let spacerMap = try XCTUnwrap(boxes["spacers"] as? [String: [String: Any]])
        XCTAssertTrue(spacerMap.isEmpty)
        let stickyMap = try XCTUnwrap(boxes["stickies"] as? [String: [String: Any]])
        XCTAssertTrue(stickyMap.isEmpty)
        let timelineMap = try XCTUnwrap(boxes["timelines"] as? [String: Any])
        XCTAssertTrue(timelineMap.isEmpty)
        let anchorMap = try XCTUnwrap(boxes["anchors"] as? [String: [Any]])
        let stageId = try XCTUnwrap(behindIds["stage"])
        let spineId = try XCTUnwrap(behindIds["spine"])
        XCTAssertEqual(anchorMap["\(spineId)"] as? [Int], [stageId, stageId])
        XCTAssertEqual(anchorMap["\(wideId)"] as? [Int], [spineId, spineId])
        XCTAssertEqual(anchorMap["\(eyeId)"] as? [Int], [stageId, stageId])
        XCTAssertNil(anchorMap["\(siblingId)"])
        XCTAssertFalse(try nonFiniteReport(in: boxes).paths.isEmpty)
        #endif

        let state = try dispatch(behindAgent, ["op": "state"])
        XCTAssertNil(state["error"])

        let tapSibling = try dispatch(behindAgent, ["op": "tap", "id": siblingId])
        XCTAssertNil(tapSibling["error"], "tap on unaffected sibling must succeed: \(tapSibling)")
        XCTAssertEqual(tapSibling["tapped"] as? Int, siblingId)
    }

    @MainActor
    func testHoldAndReleaseSourceRouteThroughAgent() throws {
        let (session, agent, _) = try boot("AGENT_PERSPECTIVE_PLAIN")
        defer { session.destroy() }
        let send = { (line: String) in try self.dispatch(agent, try self.decode(Data(line.utf8)), line: line) }
        let held = { (r: [String: Any]) in (r["faults"] as? [[String: Any]])?.contains { $0["family"] as? String == "holdSource" && $0["prefix"] as? String == "feed" } }
        let rel = #"{"op":"prefer","f\u0061ults":{"release\u0053ource":"feed"}}"#
        XCTAssertNil(try send(#"{"op":"prefer","faults":{"fail":"/x"},"media":{}}"#)["error"])
        XCTAssertEqual(held(try send(#"{"op":"prefer","f\u0061ults":{"holdSource":"feed"}}"#)), true)
        XCTAssertEqual(try decode(Data(session.agent(rel).utf8))["error"] as? String, "release source is unavailable on this host")
        let combined = "hold source and release source cannot be combined with another prefer group, drop stream or release fetch"
        XCTAssertEqual(try send(#"{"op":"prefer","extension":{},"faults":{"releaseSource":"feed"}}"#)["error"] as? String, combined)
        XCTAssertEqual(try send(#"{"op":"prefer","world":true,"media":{},"faults":{"holdSource":"feed"}}"#)["error"] as? String, combined)
        XCTAssertEqual(try send(#"{"op":"prefer","world":true,"media":{},"faults":{"releaseSource":"feed"}}"#)["error"] as? String, combined)
        XCTAssertEqual(held(try send(#"{"op":"prefer","world":true,"faults":{"holdSource":"feed"}}"#)), true)
        XCTAssertEqual(try send(#"{"op":"prefer","faults":{"holdSource":"feed","drop\u0053tream":"/absent","release":"/x"}}"#)["error"] as? String, combined)
        XCTAssertEqual(held(try send(#"{"op":"prefer","faults":{},"faults":{"releaseSource":"feed"}}"#)), true)
        XCTAssertEqual(held(try send(rel)), false)
        XCTAssertEqual(try send(rel)["error"] as? String, "release source feed: no hold is armed for feed")
    }

    @MainActor
    func testAdvanceLoopCountsRequestStopsAndApplyYieldsSeparately() {
        var calls = 0
        let finished = Agent.advanceLoop(to: 100) { allowStop in
            calls += 1
            if calls <= 4096 {
                XCTAssertTrue(allowStop)
                return (Batch(ops: [], timers: true, motion: false, clock: 0, error: nil), 100, true, 0)
            }
            XCTAssertFalse(allowStop)
            let needsApply = calls == 4097
            var batch = Batch(ops: [], timers: needsApply, motion: false, clock: 100, error: nil)
            batch.needsApply = needsApply
            return (batch, 100, false, 100)
        }
        XCTAssertNil(finished.error)
        XCTAssertEqual(finished.clock, 100)
        XCTAssertEqual(calls, 4098)

        var exactCalls = 0
        let exact = Agent.advanceLoop(to: 100) { _ in
            exactCalls += 1
            let needsApply = exactCalls <= 4096
            var batch = Batch(ops: [], timers: needsApply, motion: false, clock: 100, error: nil)
            batch.needsApply = needsApply
            return (batch, 100, false, 100)
        }
        XCTAssertNil(exact.error)
        XCTAssertEqual(exact.clock, 100)
        XCTAssertEqual(exactCalls, 4097)

        var stuckCalls = 0
        let stuck = Agent.advanceLoop(to: 100) { _ in
            stuckCalls += 1
            var batch = Batch(ops: [], timers: true, motion: false, clock: 50, error: nil)
            batch.needsApply = true
            return (batch, 100, false, 50)
        }
        XCTAssertEqual(stuck.error, "clock advance exceeded 4096 apply yields")
        XCTAssertEqual(stuck.clock, 50)
        XCTAssertEqual(stuckCalls, 4097)
    }

    #if os(macOS)
    @MainActor
    func testBufferedAnswerSourceRunsDueChangeActionAcrossClocks() throws {
        let launchFaults = getenv("EXACT_AGENT_FAIL_FETCH").map { String(cString: $0) }
        unsetenv("EXACT_AGENT_FAIL_FETCH")
        defer { if let launchFaults { setenv("EXACT_AGENT_FAIL_FETCH", launchFaults, 1) } }
        let src = """
        shape Location
          lat: number
          lon: number

        component App
          state applied = 0
          resource loc = defaultLocation() as shape Location
          action apply
            applied = loc.lat
          task react key=loc.lat
            change(apply)
          view
            text `${loc.lat}:${applied}`
        """
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        try src.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        compiler.standardError = FileHandle.nullDevice
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)
        let plan = try Data(contentsOf: dir.appendingPathComponent("app.plan"))

        let cases: [(String, Double, Bool?)] = [
            ("land", 0, nil),
            ("data", 0, true),
            ("seek", 100, nil),
            // Two text-mutating commits at `base` throttle `route_overflow` by `WAKE_MS` (100 ms), so `settle` advances there.
            ("settle", 100, true),
        ]
        for (kind, delta, expectedSettled) in cases {
            _ = NSApplication.shared
            let session = ExactApp.shared.makeSession(label: "answer-source-change-\(kind)")
            defer { session.destroy() }
            session.clock = 0
            let size = CGSize(width: 390, height: 844)
            let window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = ExactView(session: session)
            windows.append(window)
            XCTAssertNil(session.boot(plan: plan, size: size).error)
            window.orderFront(nil)
            session.presenter.viewport.layoutSubtreeIfNeeded()
            let agent = Agent(session: session)
            let initial = try dispatch(agent, ["op": "clock", "settle": true])
            XCTAssertEqual(initial["settled"] as? Bool, true)
            let base = try XCTUnwrap(initial["clock"] as? Double)
            XCTAssertNil(session.timerDue, "\(kind): expected quiescent timerDue before answerSource")
            let armed = try dispatch(agent, ["op": "prefer", "faults": ["answerSource": "defaultLocation", "value": ["lat": 5, "lon": 0]]])
            XCTAssertNil(armed["error"], "\(armed)")
            XCTAssertEqual(session.timerDue, base, "\(kind): answerSource must update cached timerDue")
            let req: [String: Any] = switch kind {
            case "land": ["op": "clock", "land": true]
            case "data": ["op": "clock", "data": true]
            case "seek": ["op": "clock", "to": base + delta]
            default: ["op": "clock", "settle": true]
            }
            let reply = try dispatch(agent, req)
            XCTAssertNil(reply["error"], "\(req): \(reply)")
            XCTAssertEqual(reply["clock"] as? Double, base + delta, "\(req): \(reply)")
            if let expectedSettled {
                XCTAssertEqual(reply["settled"] as? Bool, expectedSettled, "\(req): \(reply)")
            }
            let state = try dispatch(agent, ["op": "state"])
            let slots = try XCTUnwrap(state["slots"] as? [String: Any])
            let resources = try XCTUnwrap(state["resources"] as? [String: Any])
            let loc = try XCTUnwrap(resources["loc"] as? [String: Any])
            XCTAssertEqual(loc["lat"] as? Double, 5, "\(req): \(state)")
            XCTAssertEqual(slots["applied"] as? Double, 5, "\(req): \(state)")
        }
    }

    @MainActor
    func testClockLandAllowsExact64ApplyYieldsAndRefuses65th() throws {
        let launchFaults = getenv("EXACT_AGENT_FAIL_FETCH").map { String(cString: $0) }
        unsetenv("EXACT_AGENT_FAIL_FETCH")
        defer { if let launchFaults { setenv("EXACT_AGENT_FAIL_FETCH", launchFaults, 1) } }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        for limit in [64, 65] {
            var lines = ["component App", "  state s0 = 1"]
            for i in 1...limit { lines.append("  state s\(i) = 0") }
            for i in 1...limit {
                lines.append("  action a\(i)\n    s\(i) = 1")
                lines.append("  task t\(i) when s\(i - 1) == 1 key=s\(i - 1)\n    change(a\(i))")
            }
            lines.append("  view\n    text `${s\(limit)}`\n")
            let src = lines.joined(separator: "\n")
            let contractFile = dir.appendingPathComponent("app-\(limit).contract")
            let planFile = dir.appendingPathComponent("app-\(limit).plan")
            try src.write(to: contractFile, atomically: true, encoding: .utf8)
            let compiler = Process()
            compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
            compiler.arguments = ["build", contractFile.path, "-o", planFile.path]
            compiler.standardError = FileHandle.nullDevice
            try compiler.run(); compiler.waitUntilExit()
            XCTAssertEqual(compiler.terminationStatus, 0)
            let plan = try Data(contentsOf: planFile)

            _ = NSApplication.shared
            let session = ExactApp.shared.makeSession(label: "clock-land-limit-\(limit)")
            defer { session.destroy() }
            session.clock = 0
            let size = CGSize(width: 390, height: 844)
            let window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = ExactView(session: session)
            windows.append(window)
            XCTAssertNil(session.boot(plan: plan, size: size).error)
            window.orderFront(nil)
            session.presenter.viewport.layoutSubtreeIfNeeded()
            let agent = Agent(session: session)
            let reply = try dispatch(agent, ["op": "clock", "land": true])
            if limit == 64 {
                XCTAssertNil(reply["error"], "exact 64 yields must succeed: \(reply)")
                let state = try dispatch(agent, ["op": "state"])
                let slots = try XCTUnwrap(state["slots"] as? [String: Any])
                XCTAssertEqual(slots["s64"] as? Double, 1, "\(state)")
            } else {
                let err = try XCTUnwrap(reply["error"] as? String, "65th yield must fail: \(reply)")
                XCTAssertTrue(err.contains("clock land exceeded 64 apply yields"), "\(err)")
            }
        }
    }
    #endif

    #if os(iOS)
    @MainActor
    func testBoxesReportsVirtualizedSpacerAxesAndExtents() throws {
        let (session, agent, ids) = try boot("SCROLL_SNAP")
        defer { session.destroy() }
        session.presenter.scrollPump.settle()
        waitForMainQueue("initial list continuations")

        let tree = try decode(Data(session.agent(#"{"op":"tree"}"#).utf8))
        let nodes = try XCTUnwrap(tree["nodes"] as? [[String: Any]])
        let boxes = try decode(try XCTUnwrap(Agent.encodeReply(agent.boxes())))
        XCTAssertNil(boxes["error"])
        let spacers = try XCTUnwrap(boxes["spacers"] as? [String: [String: Any]])
        let spaces = try XCTUnwrap(boxes["spaces"] as? [String: Int])
        let owners = try XCTUnwrap(boxes["spaceOwners"] as? [String: Any])
        for (name, axis) in [("strip", "x"), ("center-y", "y")] {
            let list = try XCTUnwrap(ids[name])
            let spacer = try XCTUnwrap(nodes.first { node in
                (node["parent"] as? Int) == list
                    && ((node["props"] as? [String: Any])?["dataset"] as? String) == #"{"exact-list-spacer":""}"#
            }?["id"] as? Int)
            let metadata = try XCTUnwrap(spacers[String(spacer)])
            XCTAssertEqual(metadata["axis"] as? String, axis)
            let snapshot = try XCTUnwrap(session.presenter.collections.snapshot(UInt32(list)))
            let unmounted = snapshot.count - snapshot.rows.count
            XCTAssertGreaterThan(unmounted, 0)
            XCTAssertEqual(try XCTUnwrap(metadata["extent"] as? Double), 150 * Double(unmounted), accuracy: 0.001)
            let space = try XCTUnwrap(spaces[String(spacer)])
            XCTAssertEqual(owners[String(space)] as? Int, list)
        }
    }

    @MainActor
    func testBoxesProjectsKernelStickyTranslationThroughTransformedParent() throws {
        let (session, agent, ids) = try boot("STICKY_TAP")
        defer { session.destroy() }
        let port = try XCTUnwrap(ids["port"])
        let header = try XCTUnwrap(ids["header"])
        let portView = try XCTUnwrap(session.presenter.views[UInt32(port)])
        let headerView = try XCTUnwrap(session.presenter.views[UInt32(header)])
        let scroll = try XCTUnwrap(portView.scrollView)
        let parent = try XCTUnwrap(headerView.superview)
        XCTAssertFalse(parent === scroll)
        parent.transform = CGAffineTransform(scaleX: 1, y: 2)
        scroll.contentOffset = CGPoint(x: 0, y: 200)
        session.presenter.stickies.scrolled(UInt32(port))
        let drawn = headerView.stickyOffset
        XCTAssertGreaterThan(drawn.y, 0)
        let layout = try decode(Data(session.agent(#"{"op":"boxLayout"}"#).utf8))
        let constraints = try XCTUnwrap(layout["stickies"] as? [String: [String: Any]])
        var stale = try XCTUnwrap(constraints[String(header)])
        stale["insets"] = [20, NSNull(), NSNull(), NSNull()] as [Any]
        session.presenter.stickies.apply(UInt32(header), stale)
        XCTAssertEqual(headerView.stickyOffset.y, drawn.y + 20, accuracy: 0.001)

        let boxes = try decode(try XCTUnwrap(Agent.encodeReply(agent.boxes())))
        XCTAssertNil(boxes["error"])
        let offsets = try XCTUnwrap(boxes["stickies"] as? [String: [String: Any]])
        let tree = try decode(Data(session.agent(#"{"op":"tree"}"#).utf8))
        let nodes = try XCTUnwrap(tree["nodes"] as? [[String: Any]])
        let label = try XCTUnwrap(nodes.first { ($0["parent"] as? Int) == header }?["id"] as? Int)
        for id in [header, label] {
            let entry = try XCTUnwrap(offsets[String(id)])
            XCTAssertEqual(entry["sources"] as? [Int], [header])
            let point = try XCTUnwrap(entry["offset"] as? [Double])
            XCTAssertEqual(point[0], Double(drawn.x), accuracy: 0.001)
            XCTAssertEqual(point[1], 2 * Double(drawn.y), accuracy: 0.001)
        }
    }
    #endif
    /// `op: "layout"` with `targets` resolves targets against the live runner tree,
    /// measures them in one host snapshot via the targeted node-detail path, and rejects malformed requests.
    @MainActor
    func testLayoutTargetsSnapshotMatchesSingleTargetedLayout() throws {
        let spy = SpyWebViews()
        let savedMakeWeb = MediaLink.makeWeb
        MediaLink.makeWeb = { spy }
        defer { MediaLink.makeWeb = savedMakeWeb }

        let (session, agent, ids) = try boot("AGENT_PERSPECTIVE_PLAIN")
        defer { session.destroy() }
        let stageId = try XCTUnwrap(ids["stage"])
        let siblingId = try XCTUnwrap(ids["sibling"])

        // Confirm `SpyWebViews` is wired and ordinary `op: "tree"` calls `webviews.tree`.
        let treeReply = try dispatch(agent, ["op": "tree"])
        XCTAssertNil(treeReply["error"])
        XCTAssertEqual(spy.treeCalls, 1)

        let treeGeneration = try XCTUnwrap(treeReply["generation"] as? Int)
        let treeIncarnation = try XCTUnwrap(treeReply["incarnation"] as? Int)
        let treeEpoch = try XCTUnwrap(treeReply["epoch"] as? Int)

        let singleStage = try dispatch(agent, ["op": "layout", "id": stageId])
        let singleSibling = try dispatch(agent, ["op": "layout", "id": siblingId])
        let singleStageVp = try XCTUnwrap(((singleStage["node"] as? [String: Any])?["space"] as? [String: Any])?["viewport"] as? [String: Double])
        let singleSiblingVp = try XCTUnwrap(((singleSibling["node"] as? [String: Any])?["space"] as? [String: Any])?["viewport"] as? [String: Double])

        let byTarget = try dispatch(agent, ["op": "layout", "targets": ["stage", "sibling", "missing", "stage"]])
        XCTAssertNil(byTarget["error"])
        XCTAssertNil(byTarget["nodes"])
        XCTAssertEqual(spy.treeCalls, 1, "layout targets must not request iframe guest outlines via webviews.tree")
        XCTAssertEqual(byTarget["generation"] as? Int, treeGeneration)
        XCTAssertEqual(byTarget["incarnation"] as? Int, treeIncarnation)
        XCTAssertEqual(byTarget["epoch"] as? Int, treeEpoch)
        XCTAssertEqual(byTarget["ids"] as? [Int], [stageId, siblingId])
        let targetTree = try XCTUnwrap(byTarget["tree"] as? [[String: Any]])
        XCTAssertFalse(targetTree.isEmpty)
        let targetDetails = try XCTUnwrap(byTarget["details"] as? [[String: Any]])
        XCTAssertEqual(targetDetails.count, 2)
        for detail in targetDetails {
            XCTAssertEqual(detail["generation"] as? Int, treeGeneration)
            XCTAssertEqual(detail["incarnation"] as? Int, treeIncarnation)
            XCTAssertEqual(detail["epoch"] as? Int, treeEpoch)
        }
        XCTAssertEqual(targetDetails[0]["id"] as? Int, stageId)
        XCTAssertEqual((targetDetails[0]["props"] as? [String: Any])?["testId"] as? String, "stage")
        XCTAssertEqual(targetDetails[1]["id"] as? Int, siblingId)
        XCTAssertEqual((targetDetails[1]["props"] as? [String: Any])?["testId"] as? String, "sibling")
        XCTAssertEqual(try XCTUnwrap((targetDetails[0]["space"] as? [String: Any])?["viewport"] as? [String: Double]), singleStageVp)
        XCTAssertEqual(try XCTUnwrap((targetDetails[1]["space"] as? [String: Any])?["viewport"] as? [String: Double]), singleSiblingVp)

        for bad: [String: Any] in [
            ["op": "layout", "targets": [] as [String]],
            ["op": "layout", "id": stageId, "targets": ["stage"], "world": true],
            ["op": "layout", "targets": ["stage"], "entity": "hero"],
            ["op": "layout", "targets": ["stage"], "agree": false],
            ["op": "layout", "targets": ["stage"], "native": false],
            ["op": "layout", "targets": [1]],
            ["op": "layout", "targets": Array(repeating: "stage", count: Agent.maxLayoutTargets + 1)],
            ["op": "layout", "agree": true, "world": true],
            ["op": "layout", "id": stageId, "native": [:] as [String: Any], "world": true],
        ] {
            let reply = try dispatch(agent, bad)
            XCTAssertEqual(reply["malformed"] as? Bool, true, "expected malformed refusal for \(bad), got \(reply)")
        }

        // Canonically equivalent testIds (`\u{00e9}` vs `e\u{0301}`) match and deduplicate by UTF-8 bytes,
        // matching the runner, web, and painted hosts rather than Swift String canonical equality.
        let composed = "\u{00e9}"
        let decomposed = "e\u{0301}"
        let rawPayload = try JSONSerialization.data(withJSONObject: [
            "nodes": [
                ["id": 10, "props": ["testId": composed]],
                ["id": 11, "props": ["testId": decomposed]],
            ],
            "targets": [composed, decomposed, composed],
        ])
        let parsed = try decode(rawPayload)
        let canonNodes = try XCTUnwrap(parsed["nodes"] as? [[String: Any]])
        let canonTargets = try XCTUnwrap(parsed["targets"] as? [String])
        XCTAssertEqual(Agent.resolveLayoutTargetIds(nodes: canonNodes, targets: [canonTargets[0]]), [10])
        XCTAssertEqual(Agent.resolveLayoutTargetIds(nodes: canonNodes, targets: [canonTargets[1]]), [11])
        XCTAssertEqual(Agent.resolveLayoutTargetIds(nodes: canonNodes, targets: canonTargets), [10, 11])
    }

    func testLayoutSnapshotPinsCommitAndRefusesSpannedCommits() throws {
        let viewport = CGSize(width: 390, height: 844)
        let treeNodes: [[String: Any]] = [
            ["id": 1, "type": "Button", "props": ["testId": "row"]],
            ["id": 2, "type": "Box", "props": ["testId": "row-at"]],
        ]
        func treeReply(_ tags: Agent.SnapshotTags) -> [String: Any] {
            [
                "generation": tags.generation,
                "incarnation": tags.incarnation,
                "epoch": tags.epoch,
                "nodes": treeNodes,
            ]
        }
        func detailReply(_ id: Int, testId: String, top: Double, tags: Agent.SnapshotTags) -> [String: Any] {
            [
                "generation": tags.generation,
                "incarnation": tags.incarnation,
                "epoch": tags.epoch,
                "id": id,
                "type": id == 1 ? "Button" : "Box",
                "props": ["testId": testId],
                "space": ["viewport": ["x": 0.0, "y": top, "w": 120.0, "h": 40.0]],
            ]
        }

        // Consistent commit preserves generation, incarnation and epoch from the resolving tree.
        let pinned = Agent.SnapshotTags(generation: 3, incarnation: 2, epoch: 7)
        let ok = Agent.assembleLayoutTargets(
            targets: ["row", "row-at"],
            readTree: { treeReply(pinned) },
            applyVisibility: { $0 },
            readDetails: { ids, expected in
                Agent.assembleLayoutDetails(
                    ids: ids,
                    expected: expected,
                    readTags: { pinned },
                    readDetail: { id in detailReply(id, testId: id == 1 ? "row" : "row-at", top: id == 1 ? 26 : 20, tags: pinned) },
                    clock: 300,
                    viewport: viewport
                )
            }
        )
        XCTAssertNil(ok["error"])
        XCTAssertEqual(Agent.SnapshotTags(ok), pinned)
        XCTAssertEqual(ok["ids"] as? [Int], [1, 2])
        XCTAssertEqual((ok["details"] as? [[String: Any]])?.count, 2)

        // Commit adding a second `row` between the tree read and detail #1 refuses the snapshot.
        let nextEpoch = Agent.SnapshotTags(generation: 3, incarnation: 2, epoch: 8)
        let afterTreeCommit = Agent.assembleLayoutTargets(
            targets: ["row", "row-at"],
            readTree: { treeReply(pinned) },
            applyVisibility: { $0 },
            readDetails: { ids, expected in
                Agent.assembleLayoutDetails(
                    ids: ids,
                    expected: expected,
                    readTags: { nextEpoch },
                    readDetail: { id in detailReply(id, testId: id == 1 ? "row" : "row-at", top: 20, tags: nextEpoch) },
                    clock: 300,
                    viewport: viewport
                )
            }
        )
        XCTAssertNotNil(afterTreeCommit["error"] as? String)
        XCTAssertNil(afterTreeCommit["malformed"])
        XCTAssertNil(afterTreeCommit["details"])

        // Commit between detail #1 (`row.top = 26` at epoch 7) and detail #2 (`row-at.top = 20` at epoch 8) is refused.
        let midDetailsCommit = Agent.assembleLayoutTargets(
            targets: ["row", "row-at"],
            readTree: { treeReply(pinned) },
            applyVisibility: { $0 },
            readDetails: { ids, expected in
                Agent.assembleLayoutDetails(
                    ids: ids,
                    expected: expected,
                    readTags: { nextEpoch },
                    readDetail: { id in
                        id == 1
                            ? detailReply(1, testId: "row", top: 26, tags: pinned)
                            : detailReply(2, testId: "row-at", top: 20, tags: nextEpoch)
                    },
                    clock: 300,
                    viewport: viewport
                )
            }
        )
        XCTAssertNotNil(midDetailsCommit["error"] as? String)
        XCTAssertNil(midDetailsCommit["malformed"])
        XCTAssertNil(midDetailsCommit["details"])

        // Commit after the last detail before the final tags read is refused (including empty `ids`).
        for wanted in [["row", "row-at"], ["missing"]] {
            let afterDetailsCommit = Agent.assembleLayoutTargets(
                targets: wanted,
                readTree: { treeReply(pinned) },
                applyVisibility: { $0 },
                readDetails: { ids, expected in
                    Agent.assembleLayoutDetails(
                        ids: ids,
                        expected: expected,
                        readTags: { nextEpoch },
                        readDetail: { id in detailReply(id, testId: id == 1 ? "row" : "row-at", top: 20, tags: pinned) },
                        clock: 300,
                        viewport: viewport
                    )
                }
            )
            XCTAssertNotNil(afterDetailsCommit["error"] as? String, "expected refusal for \(wanted)")
            XCTAssertNil(afterDetailsCommit["malformed"], "commit span must stay a host refusal for \(wanted)")
            XCTAssertNil(afterDetailsCommit["details"])
        }

        // Generation change, incarnation change, and omitted detail commit tags are all refused.
        for shifted in [
            Agent.SnapshotTags(generation: 4, incarnation: 2, epoch: 7),
            Agent.SnapshotTags(generation: 3, incarnation: 3, epoch: 7),
        ] {
            let changed = Agent.assembleLayoutDetails(
                ids: [1, 2],
                expected: pinned,
                readTags: { shifted },
                readDetail: { id in detailReply(id, testId: id == 1 ? "row" : "row-at", top: 20, tags: shifted) },
                clock: 300,
                viewport: viewport
            )
            XCTAssertNotNil(changed["error"] as? String)
            XCTAssertNil(changed["malformed"])
            XCTAssertNil(changed["details"])
        }

        // Missing or invalid commit identity is a protocol fault (`malformed: true`), never a deferred host refusal.
        for badDetail: [String: Any] in [
            ["id": 1, "type": "Button", "props": ["testId": "row"]],
            ["generation": -1, "incarnation": 2, "epoch": 7, "id": 1, "type": "Button", "props": ["testId": "row"]],
            ["generation": 3, "incarnation": true, "epoch": 7, "id": 1, "type": "Button", "props": ["testId": "row"]],
            ["error": "node #1: unreadable"],
        ] {
            let missingTagsDetail = Agent.assembleLayoutDetails(
                ids: [1],
                expected: pinned,
                readTags: { pinned },
                readDetail: { _ in badDetail },
                clock: 300,
                viewport: viewport
            )
            XCTAssertEqual(missingTagsDetail["malformed"] as? Bool, true, "missing/invalid detail tags must set malformed: \(badDetail)")
            XCTAssertNotNil(missingTagsDetail["error"] as? String)
            XCTAssertNil(missingTagsDetail["details"])
        }

        let unreadableFinalTags = Agent.assembleLayoutDetails(
            ids: [1],
            expected: pinned,
            readTags: { nil },
            readDetail: { id in detailReply(id, testId: "row", top: 20, tags: pinned) },
            clock: 300,
            viewport: viewport
        )
        XCTAssertEqual(unreadableFinalTags["malformed"] as? Bool, true)
        XCTAssertNotNil(unreadableFinalTags["error"] as? String)
        XCTAssertNil(unreadableFinalTags["details"])

        for badTree: [String: Any]? in [
            nil,
            ["nodes": treeNodes, "incarnation": 2, "epoch": 7],
            ["generation": 3, "incarnation": 2, "epoch": 7],
        ] {
            let unreadableTree = Agent.assembleLayoutTargets(
                targets: ["row"],
                readTree: { badTree },
                applyVisibility: { $0 },
                readDetails: { _, _ in XCTFail("readDetails must not run for unreadable tree"); return [:] }
            )
            XCTAssertEqual(unreadableTree["malformed"] as? Bool, true)
            XCTAssertNotNil(unreadableTree["error"] as? String)
            XCTAssertNil(unreadableTree["details"])
        }
    }

    /// A layout snapshot joins the runner's tree to the presenter's views. A batch the runner made after the
    /// carrier's `drainAll` (one the owner published, or on the Mac one that staged) lands before the read; one that
    /// cannot land refuses the read as a host refusal, not a malformed reply.
    @MainActor
    func testLayoutSnapshotReadsTheCommitThePresenterApplied() throws {
        let (session, agent, ids) = try boot("AGENT_LAYOUT_SWAP")
        defer { session.destroy() }
        let swap = UInt32(try XCTUnwrap(ids["swap"]))
        let first = try XCTUnwrap(ids["row"]), second = try XCTUnwrap(ids["other"])
        func rowTop() throws -> (id: Int, top: Double) {
            let reply = try dispatch(agent, ["op": "layout", "targets": ["row"]])
            XCTAssertNil(reply["error"], "\(reply)")
            let detail = try XCTUnwrap((reply["details"] as? [[String: Any]])?.first, "\(reply)")
            let viewport = try XCTUnwrap((detail["space"] as? [String: Any])?["viewport"] as? [String: Any])
            return (try XCTUnwrap(detail["id"] as? Int), try XCTUnwrap(viewport["y"] as? Double))
        }
        let resting = try rowTop()
        XCTAssertEqual(resting.id, first)

        // The owner's press, published and not landed: the runner's "row" is the second box, 140 points lower.
        session.publishTickForTests(session.runtime.press(swap, now: session.now()))
        let pressed = try rowTop()
        XCTAssertEqual(pressed.id, second)
        XCTAssertEqual(pressed.top - resting.top, 140, accuracy: 0.5)

        // A single published batch mid-apply (`landFill` already removed it from `pending` before calling `applyNow`):
        // every queue is empty, yet the presenter still holds the old rectangle until `presenter.apply` runs.
        var landingCallbackRuns = 0
        session.onApplyForTests = { _ in
            landingCallbackRuns += 1
            XCTAssertTrue(session.pending.isEmpty)
            XCTAssertFalse(session.hasPublished())
            let refused = try! self.dispatch(agent, ["op": "layout", "targets": ["row"]])
            XCTAssertNotNil(refused["error"] as? String, "single-batch landFill callback must refuse targets: \(refused)")
            XCTAssertNil(refused["malformed"])
            XCTAssertNil(refused["details"])
        }
        defer { session.onApplyForTests = nil }
        session.publishTickForTests(session.runtime.press(swap, now: session.now()))
        session.landFill()
        session.onApplyForTests = nil
        XCTAssertEqual(landingCallbackRuns, 1)
        let backAfterSingleLanding = try rowTop()
        XCTAssertEqual(backAfterSingleLanding.id, first)
        XCTAssertEqual(backAfterSingleLanding.top, resting.top, accuracy: 0.5)

        // A single direct `apply` mid-apply (`landing` is false and every queue is empty; `insideApply` is true).
        var directCallbackRuns = 0
        session.onApplyForTests = { _ in
            directCallbackRuns += 1
            XCTAssertFalse(session.landing)
            XCTAssertTrue(session.insideApply)
            XCTAssertTrue(session.pending.isEmpty)
            XCTAssertFalse(session.hasPublished())
            let refused = try! self.dispatch(agent, ["op": "layout", "targets": ["row"]])
            XCTAssertNotNil(refused["error"] as? String, "single-batch direct apply callback must refuse targets: \(refused)")
            XCTAssertNil(refused["malformed"])
            XCTAssertNil(refused["details"])
        }
        session.apply(session.runtime.press(swap, now: session.now()))
        session.onApplyForTests = nil
        XCTAssertEqual(directCallbackRuns, 1)
        let directApplied = try rowTop()
        XCTAssertEqual(directApplied.id, second)
        XCTAssertEqual(directApplied.top - resting.top, 140, accuracy: 0.5)

        // A request served inside a landing cannot land what the owner published meanwhile.
        session.landing = true
        session.publishTickForTests(session.runtime.press(swap, now: session.now()))
        let refused = try dispatch(agent, ["op": "layout", "targets": ["row"]])
        XCTAssertNotNil(refused["error"] as? String, "\(refused)")
        XCTAssertNil(refused["malformed"])
        XCTAssertNil(refused["details"])
        session.landing = false
        let back = try rowTop()
        XCTAssertEqual(back.id, first)
        XCTAssertEqual(back.top, resting.top, accuracy: 0.5)
    }

    @MainActor
    func testEncodeReplyPreservesCallerNonFiniteKeyAndWritesDiagnosticUnderUnusedKey() throws {
        // Direct collision: caller's top-level `nonFinite` survives untouched.
        let reply: [String: Any] = ["nonFinite": ["record": 1], "box": [0, 0, Double.nan, 10]]
        let decoded = try decode(try XCTUnwrap(Agent.encodeReply(reply)))
        XCTAssertEqual((decoded["nonFinite"] as? [String: Any])?["record"] as? Int, 1)
        let box = try XCTUnwrap(decoded["box"] as? [Any])
        XCTAssertEqual(box.count, 4)
        XCTAssertTrue(box[2] is NSNull)
        let diag = try XCTUnwrap(decoded["nonFinite_2"] as? [String: Any])
        XCTAssertEqual(diag["reason"] as? String, Agent.nonFiniteReason)
        XCTAssertEqual(pathStrings(try XCTUnwrap(diag["paths"] as? [[Any]])), ["box.2"])
        XCTAssertEqual(diag["more"] as? Int, 0)
        XCTAssertEqual(diag["counts"] as? [String: Int], ["box": 1])

        // Occupied fallback keys keep incrementing until an unused key is found.
        let chained: [String: Any] = [
            "nonFinite": ["record": 1],
            "nonFinite_2": "occupied",
            "box": [Double.infinity],
        ]
        let chainedDecoded = try decode(try XCTUnwrap(Agent.encodeReply(chained)))
        XCTAssertEqual((chainedDecoded["nonFinite"] as? [String: Any])?["record"] as? Int, 1)
        XCTAssertEqual(chainedDecoded["nonFinite_2"] as? String, "occupied")
        let chainedDiag = try XCTUnwrap(chainedDecoded["nonFinite_3"] as? [String: Any])
        XCTAssertEqual(pathStrings(try XCTUnwrap(chainedDiag["paths"] as? [[Any]])), ["box.0"])

        // A non-finite scalar inside the caller's own `nonFinite` field is sanitized in place without losing the field.
        let nestedCollision: [String: Any] = ["nonFinite": ["metric": Double.nan, "ok": 7]]
        let nestedDecoded = try decode(try XCTUnwrap(Agent.encodeReply(nestedCollision)))
        let callerField = try XCTUnwrap(nestedDecoded["nonFinite"] as? [String: Any])
        XCTAssertTrue(callerField["metric"] is NSNull)
        XCTAssertEqual(callerField["ok"] as? Int, 7)
        let nestedDiag = try XCTUnwrap(nestedDecoded["nonFinite_2"] as? [String: Any])
        XCTAssertEqual(pathStrings(try XCTUnwrap(nestedDiag["paths"] as? [[Any]])), ["nonFinite.metric"])
        XCTAssertEqual(nestedDiag["counts"] as? [String: Int], ["nonFinite": 1])

        // End-to-end `AgentLink.hostState` on `op: "state"`: caller's `nonFinite` survives alongside a sibling NaN.
        let (session, agent, _) = try boot("AGENT_PERSPECTIVE_PLAIN")
        defer { session.destroy() }
        AgentLink.install()
        let savedHostState = AgentLink.hostState
        AgentLink.hostState = { ["nonFinite": ["record": 1], "probe": Double.nan] }
        defer { AgentLink.hostState = savedHostState }
        let state = try dispatch(agent, ["op": "state"])
        XCTAssertEqual((state["nonFinite"] as? [String: Any])?["record"] as? Int, 1)
        XCTAssertTrue(state["probe"] is NSNull)
        let stateDiag = try XCTUnwrap(state["nonFinite_2"] as? [String: Any])
        XCTAssertEqual(stateDiag["reason"] as? String, Agent.nonFiniteReason)
        XCTAssertEqual(pathStrings(try XCTUnwrap(stateDiag["paths"] as? [[Any]])), ["probe"])
        XCTAssertEqual(stateDiag["counts"] as? [String: Int], ["probe": 1])
    }

    @MainActor
    func testSaveTraceSanitizesPerspectiveBehindEyeLayout() throws {
        let savedMeasured = FrameSampler.measured
        FrameSampler.measured = true
        defer { FrameSampler.measured = savedMeasured }

        let (behindSession, _, _) = try boot("AGENT_PERSPECTIVE_BEHIND")
        defer { behindSession.destroy() }
        let behindUrl = try behindSession.saveTrace().get()
        defer { try? FileManager.default.removeItem(at: behindUrl) }
        let behindTrace = try decode(try Data(contentsOf: behindUrl))
        XCTAssertNotNil(behindTrace["layout"])
        let behindReport = try nonFiniteReport(in: behindTrace)
        XCTAssertFalse(behindReport.paths.isEmpty)
        XCTAssertGreaterThan(behindReport.counts["layout"] ?? 0, 0)
        XCTAssertTrue(behindReport.paths.allSatisfy { ($0.first as? String) == "layout" })

        let (plainSession, _, _) = try boot("AGENT_PERSPECTIVE_PLAIN")
        defer { plainSession.destroy() }
        let plainUrl = try plainSession.saveTrace().get()
        defer { try? FileManager.default.removeItem(at: plainUrl) }
        let plainTrace = try decode(try Data(contentsOf: plainUrl))
        XCTAssertNotNil(plainTrace["layout"])
        XCTAssertNil(plainTrace[Agent.nonFiniteKey])
    }
}
#endif
