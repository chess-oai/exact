// Compiled with Photos.swift, Library.swift, AgentLibrary.swift and Changes.swift by
// content-version.test.mjs. Exercises PhotoKitLibrary.contentVersion, dateMillis
// classification with PhotoKit's reference-date cursors (including non-finite creation dates
// and base-revision cursor resumption), atomic PhotoKitLibrary.copy staging, and
// AgentLibrary's contentVersion rules. All scratch files live in the work directory passed
// on the command line so the Bun harness removes everything on exit.
import CoreData
import CoreLocation
import ExactPackage
import Foundation
import ImageIO
import Photos
import UniformTypeIdentifiers

@main
private struct ContentVersionTests {
    static func main() {
        guard CommandLine.arguments.count == 2 else {
            print("FAIL: expected work directory argument")
            exit(1)
        }
        let workDir = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
        let failures = run(in: workDir)
        print("contentVersion: \(failures) failures")
        exit(failures == 0 ? 0 : 1)
    }

    private static func run(in workDir: URL) -> Int {
        var failures = 0
        func check(_ name: String, _ ok: Bool, _ detail: String = "") {
            if !ok {
                failures += 1
                print("FAIL: \(name)\(detail.isEmpty ? "" : " — \(detail)")")
            }
        }

        let t0 = Date(timeIntervalSince1970: 0)
        let t1 = Date(timeIntervalSince1970: 1_781_197_620.123456)
        let t2 = Date(timeIntervalSince1970: 1_781_197_620.654321)

        // OS floor, unedited, adjusted without timestamp, epoch 0, sub-second, 1-ULP native
        // reference-date neighbors, signed zero, revert, non-finite / *1000-overflow, and large finite timestamps.
        check("unsupported floor is nil",
              PhotoKitLibrary.contentVersion(hasAdjustments: false, adjustmentTimestamp: nil, supported: false) == nil
              && PhotoKitLibrary.contentVersion(hasAdjustments: true, adjustmentTimestamp: t1, supported: false) == nil)
        let unedited = PhotoKitLibrary.contentVersion(hasAdjustments: false, adjustmentTimestamp: nil, supported: true)
        check("unedited without timestamp is \"0\"", unedited == "0", "got \(String(describing: unedited))")
        check("adjusted without timestamp is nil",
              PhotoKitLibrary.contentVersion(hasAdjustments: true, adjustmentTimestamp: nil, supported: true) == nil)
        let edit0 = PhotoKitLibrary.contentVersion(hasAdjustments: true, adjustmentTimestamp: t0, supported: true)
        let edit1 = PhotoKitLibrary.contentVersion(hasAdjustments: true, adjustmentTimestamp: t1, supported: true)
        let edit2 = PhotoKitLibrary.contentVersion(hasAdjustments: true, adjustmentTimestamp: t2, supported: true)
        check("edits are non-nil and distinct from unedited and each other",
              edit0 != nil && edit0 != unedited && edit1 != nil && edit1 != unedited && edit2 != nil && edit2 != edit1)
        let refBase: Double = 800_000_000.0
        let ulp1 = PhotoKitLibrary.contentVersion(hasAdjustments: true, adjustmentTimestamp: Date(timeIntervalSinceReferenceDate: refBase), supported: true)
        let ulp2 = PhotoKitLibrary.contentVersion(hasAdjustments: true, adjustmentTimestamp: Date(timeIntervalSinceReferenceDate: refBase.nextUp), supported: true)
        check("adjacent native adjustment timestamps (800000000.0 and nextUp) produce distinct keys",
              ulp1 != nil && ulp2 != nil && ulp1 != ulp2,
              "ulp1=\(String(describing: ulp1)) ulp2=\(String(describing: ulp2))")
        let negEpochZero = PhotoKitLibrary.contentVersion(hasAdjustments: true, adjustmentTimestamp: Date(timeIntervalSince1970: -0.0), supported: true)
        let posEpochZero = PhotoKitLibrary.contentVersion(hasAdjustments: true, adjustmentTimestamp: Date(timeIntervalSince1970: 0.0), supported: true)
        let negRefZero = PhotoKitLibrary.contentVersion(hasAdjustments: true, adjustmentTimestamp: Date(timeIntervalSinceReferenceDate: -0.0), supported: true)
        let posRefZero = PhotoKitLibrary.contentVersion(hasAdjustments: true, adjustmentTimestamp: Date(timeIntervalSinceReferenceDate: 0.0), supported: true)
        check("-0.0 and +0.0 timestamps produce equal keys",
              negEpochZero != nil && negEpochZero == posEpochZero && negRefZero != nil && negRefZero == posRefZero)
        let reverted = PhotoKitLibrary.contentVersion(hasAdjustments: false, adjustmentTimestamp: t1, supported: true)
        check("reverted differs from unedited and from edit at same timestamp",
              reverted != nil && reverted != unedited && reverted != edit1)
        for bad in [Double.nan, Double.infinity, -Double.infinity, 1e306, -1e306] {
            let d = Date(timeIntervalSinceReferenceDate: bad)
            check("non-finite/overflow \(bad) maps to nil",
                  PhotoKitLibrary.dateMillis(d) == nil
                  && PhotoKitLibrary.contentVersion(hasAdjustments: true, adjustmentTimestamp: d, supported: true) == nil)
        }
        check("dateMillis nil and epoch 0", PhotoKitLibrary.dateMillis(nil) == nil && PhotoKitLibrary.dateMillis(t0) == 0.0)
        check("large finite timestamp encodes cleanly",
              PhotoKitLibrary.contentVersion(hasAdjustments: true, adjustmentTimestamp: Date(timeIntervalSince1970: 1e20), supported: true) != nil)

        // Complete photoAssets and photoChanges replies with odd non-finite dates serialize to JSON.
        func makeAsset(_ id: String, created: Date?, modified: Date?, adjusted: Date?, supported: Bool = true) -> [String: Any] {
            PhotoKitLibrary.assetJSON(
                id: id, width: 640, height: 480, creationDate: created, favorite: false,
                mediaSubtypes: [], burstIdentifier: nil, hasAdjustments: true,
                modificationDate: modified, adjustmentTimestamp: adjusted, supportsContentVersion: supported)
        }
        let goodAsset = makeAsset("good-1", created: t0, modified: t1, adjusted: t2)
        let oddAll = makeAsset("odd-1", created: Date(timeIntervalSinceReferenceDate: -.infinity),
                               modified: Date(timeIntervalSinceReferenceDate: 1e306),
                               adjusted: Date(timeIntervalSinceReferenceDate: .nan))
        let oddAdj = makeAsset("odd-2", created: t0, modified: t1, adjusted: Date(timeIntervalSinceReferenceDate: .infinity))
        let floorAsset = makeAsset("floor-1", created: t0, modified: t1, adjusted: t2, supported: false)

        let assetsReply: [String: Any] = ["assets": [goodAsset, oddAll, oddAdj, floorAsset], "cursor": NSNull()]
        let assetsData = JSONSerialization.isValidJSONObject(assetsReply) ? (try? JSONSerialization.data(withJSONObject: assetsReply)) : nil
        let decoded = assetsData.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }?["assets"] as? [[String: Any]]
        check("complete photoAssets reply with odd non-finite dates serializes cleanly", decoded?.count == 4)
        if let decoded, decoded.count == 4 {
            let gA = decoded[0]["apple"] as? [String: Any], o1A = decoded[1]["apple"] as? [String: Any]
            let o2A = decoded[2]["apple"] as? [String: Any], fA = decoded[3]["apple"] as? [String: Any]
            check("valid sibling preserved; non-finite and below-floor dates emit null",
                  (decoded[0]["creationDate"] as? Double) == 0.0 && (decoded[0]["contentVersion"] as? String) == edit2
                  && (gA?["adjustmentTimestamp"] as? Double) == t2.timeIntervalSince1970 * 1000
                  && decoded[1]["creationDate"] is NSNull && decoded[1]["contentVersion"] is NSNull
                  && o1A?["modificationDate"] is NSNull && o1A?["adjustmentTimestamp"] is NSNull
                  && (decoded[2]["creationDate"] as? Double) == 0.0 && decoded[2]["contentVersion"] is NSNull && o2A?["adjustmentTimestamp"] is NSNull
                  && decoded[3]["contentVersion"] is NSNull && fA?["adjustmentTimestamp"] is NSNull
                  && (fA?["modificationDate"] as? Double) == t1.timeIntervalSince1970 * 1000)
        }

        let changesReply = ChangeToken(backend: "photokit", access: "full", subtypes: [], at: "tok-1")
            .answer(added: [goodAsset], updated: [oddAll, oddAdj], deleted: ["gone-1"], more: false)
        let changesData = JSONSerialization.isValidJSONObject(changesReply) ? (try? JSONSerialization.data(withJSONObject: changesReply)) : nil
        let updated = changesData.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }?["updated"] as? [[String: Any]]
        check("complete photoChanges reply holding odd non-finite assets serializes cleanly",
              updated?.count == 2 && updated?[0]["creationDate"] is NSNull
              && (updated?[1]["apple"] as? [String: Any])?["adjustmentTimestamp"] is NSNull)

        // PhotoKit pagination over CoreData SQLite: reference-date cursors stay compatible with
        // base-revision cursors, and dateMillis classifies non-finite dates as undated.
        let model = NSManagedObjectModel()
        let entity = NSEntityDescription()
        entity.name = "AssetRow"
        entity.managedObjectClassName = NSStringFromClass(NSManagedObject.self)
        let idAttr = NSAttributeDescription(); idAttr.name = "localIdentifier"; idAttr.attributeType = .stringAttributeType
        let dateAttr = NSAttributeDescription(); dateAttr.name = "creationDate"; dateAttr.attributeType = .dateAttributeType; dateAttr.isOptional = true
        entity.properties = [idAttr, dateAttr]
        model.entities = [entity]

        let psc = NSPersistentStoreCoordinator(managedObjectModel: model)
        let sqliteURL = workDir.appendingPathComponent("cursor.sqlite")
        do {
            let store = try psc.addPersistentStore(ofType: NSSQLiteStoreType, configurationName: nil, at: sqliteURL, options: nil)
            defer { try? psc.remove(store) }
            let ctx = NSManagedObjectContext(concurrencyType: .mainQueueConcurrencyType)
            ctx.persistentStoreCoordinator = psc

            let tRound = (0..<1000).lazy
                .map { Date(timeIntervalSince1970: 1_781_197_620.0 + Double($0) * 0.000001) }
                .first { Date(timeIntervalSince1970: ($0.timeIntervalSince1970 * 1000) / 1000) != $0 }
                ?? Date(timeIntervalSince1970: 1_781_197_620.000001)
            let rows: [(String, Date?)] = [
                ("d-tie-b", t2), ("d-tie-a", t2), ("d-round-b", tRound), ("d-round-a", tRound),
                ("d-older", Date(timeIntervalSince1970: 1_780_000_000.0)),
                ("d-ulp-hi", Date(timeIntervalSinceReferenceDate: refBase.nextUp)),
                ("d-ulp-lo", Date(timeIntervalSinceReferenceDate: refBase)),
                ("u-z-inf", Date(timeIntervalSinceReferenceDate: .infinity)),
                ("u-m-huge", Date(timeIntervalSinceReferenceDate: 1e306)),
                ("u-k-ninf", Date(timeIntervalSinceReferenceDate: -.infinity)),
                ("u-h-nan", Date(timeIntervalSinceReferenceDate: .nan)),
                ("u-b-nil", nil),
                ("u-a-nhuge", Date(timeIntervalSinceReferenceDate: -1e306)),
            ]
            for (id, d) in rows {
                let obj = NSEntityDescription.insertNewObject(forEntityName: "AssetRow", into: ctx)
                obj.setValue(id, forKey: "localIdentifier")
                obj.setValue(d, forKey: "creationDate")
            }
            try ctx.save()

            func fetchPage(_ limit: Int, cursor: String?) -> (ids: [String], reply: [String: Any], cursor: String?, error: Bool) {
                let after: PageCursor.Key?
                do { after = try PageCursor.key("photokit", cursor) } catch { return ([], PageCursor.refused, nil, true) }
                let (items, next) = PhotoKitLibrary.page(
                    limit, after: after,
                    id: { $0.value(forKey: "localIdentifier") as! String },
                    creationDate: { $0.value(forKey: "creationDate") as? Date },
                    fetch: { predicate, first in
                        let req = NSFetchRequest<NSManagedObject>(entityName: "AssetRow")
                        req.predicate = predicate
                        req.sortDescriptors = [NSSortDescriptor(key: "creationDate", ascending: false)]
                        req.fetchLimit = first
                        return (try? ctx.fetch(req)) ?? []
                    })
                let ids = items.map { $0.value(forKey: "localIdentifier") as! String }
                let out = items.map { makeAsset($0.value(forKey: "localIdentifier") as! String,
                                                created: $0.value(forKey: "creationDate") as? Date, modified: nil, adjusted: nil) }
                return (ids, ["assets": out, "cursor": next ?? NSNull()], next, false)
            }

            let expectedOrder = rows.map(\.0)

            // Literal cursor captured from base revision 517a7c4f5 for ("d-tie-b", t2):
            // base64("photokit\n802890420.654321\nd-tie-b") — seconds since 2001 reference date.
            let baseCursor = "cGhvdG9raXQKODAyODkwNDIwLjY1NDMyMQpkLXRpZS1i"
            let first1 = fetchPage(1, cursor: nil)
            let resumed = fetchPage(6, cursor: baseCursor)
            check("base-revision saved PhotoKit cursor matches emitted unit and resumes remaining dated assets in order",
                  !first1.error && !resumed.error && first1.cursor == baseCursor
                  && resumed.ids == Array(expectedOrder[1..<7]),
                  "firstCursor=\(String(describing: first1.cursor)) resumed=\(resumed.ids)")

            // Non-final page ending on +inf creationDate: serializes and cursor advances to next asset.
            let p1 = fetchPage(8, cursor: nil)
            let p1Key = (try? PageCursor.key("photokit", p1.cursor)) ?? nil
            let p2 = fetchPage(8, cursor: p1.cursor)
            check("non-final page ending on +inf creationDate serializes and cursor follows cleanly",
                  !p1.error && !p2.error && p1.ids == Array(expectedOrder.prefix(8)) && p1.ids.last == "u-z-inf"
                  && p1Key != nil && p1Key?.date == nil && p1Key?.id == "u-z-inf"
                  && JSONSerialization.isValidJSONObject(p1.reply) && (try? JSONSerialization.data(withJSONObject: p1.reply)) != nil
                  && p2.ids == Array(expectedOrder.dropFirst(8)) && p2.cursor == nil,
                  "p1=\(p1.ids) cursor=\(String(describing: p1.cursor)) p2=\(p2.ids) err=\(p2.error)")

            // Walk all 13 rows 1 asset per page across ties, 1-ULP dates, and non-finite dates.
            var seen: [String] = [], cur: String? = nil, walkFailed = false
            for _ in 0..<(expectedOrder.count + 2) {
                let step = fetchPage(1, cursor: cur)
                if step.error || !JSONSerialization.isValidJSONObject(step.reply) { walkFailed = true; break }
                seen += step.ids
                cur = step.cursor
                if cur == nil { break }
            }
            check("1-per-page walk visits every asset once in order", !walkFailed && cur == nil && seen == expectedOrder, "seen=\(seen)")
        } catch {
            check("CoreData SQLite pagination setup", false, "\(error)")
        }

        // Bundled fixtures keep a deterministic contentVersion; two agent sessions sharing app:/tmp
        // that import different images under the same name both report contentVersion == nil.
        let lib = AgentLibrary()
        lib.access = "full"
        var fixtureBytes: Data?
        if let f1 = lib.asset("agent-1"), let f2 = lib.asset("agent-2"),
           let b1 = try? Data(contentsOf: f1.file), let b2 = try? Data(contentsOf: f2.file) {
            fixtureBytes = b1
            let expected1 = String(AgentLibrary.sha256(b1).prefix(16))
            let sharedTmp = workDir.appendingPathComponent("shared-tmp", isDirectory: true)
            func makeSession(_ id: String) -> PhotosModule {
                let ctx = ExactPackageContext(
                    agent: true, session: id, temporary: sharedTmp,
                    changed: { _ in }, log: { _ in }, now: { 0 },
                    file: { path in
                        guard path.hasPrefix("app:/tmp/") else { return nil }
                        return sharedTmp.appendingPathComponent(String(path.dropFirst("app:/tmp/".count)))
                    })
                let mod = PhotosModule(context: ctx)
                mod.preferred(["photoLibraryStatus": ["access": "full"]])
                return mod
            }
            func callLater(_ mod: PhotosModule, _ name: String, _ args: [String: Any]) -> [String: Any] {
                var out: [String: Any] = [:]
                mod.later(name, args, preferred: nil) { out = $0 }
                return out
            }
            let s1 = makeSession("s1"), s2 = makeSession("s2")
            do {
                try FileManager.default.createDirectory(at: sharedTmp, withIntermediateDirectories: true)
                try b1.write(to: sharedTmp.appendingPathComponent("in-1.jpg"))
                try b2.write(to: sharedTmp.appendingPathComponent("in-2.jpg"))
                let tok1 = callLater(s1, "photoChanges", [:])["token"] as? String ?? ""
                let tok2 = callLater(s2, "photoChanges", [:])["token"] as? String ?? ""
                let add1 = callLater(s1, "addToPhotoLibrary", ["path": "app:/tmp/in-1.jpg"])["asset"] as? String
                let add2 = callLater(s2, "addToPhotoLibrary", ["path": "app:/tmp/in-2.jpg"])["asset"] as? String
                let copy1 = callLater(s1, "copyPhotoAsset", ["asset": "agent-7"])
                let copiedPath = (copy1["path"] as? String).map { String($0.dropFirst("app:/tmp/".count)) }
                let copiedBytes = copiedPath.flatMap { try? Data(contentsOf: sharedTmp.appendingPathComponent($0)) }
                let assets1 = callLater(s1, "photoAssets", ["limit": 20])["assets"] as? [[String: Any]] ?? []
                let assets2 = callLater(s2, "photoAssets", ["limit": 20])["assets"] as? [[String: Any]] ?? []
                let ch1 = callLater(s1, "photoChanges", ["since": tok1])["added"] as? [[String: Any]] ?? []
                let ch2 = callLater(s2, "photoChanges", ["since": tok2])["added"] as? [[String: Any]] ?? []
                let s1Fixture = assets1.first { ($0["id"] as? String) == "agent-1" }
                let s1Import = assets1.first { ($0["id"] as? String) == "agent-7" }
                let s2Import = assets2.first { ($0["id"] as? String) == "agent-7" }
                let ch1Import = ch1.first { ($0["id"] as? String) == "agent-7" }
                let ch2Import = ch2.first { ($0["id"] as? String) == "agent-7" }
                let expectedFixtureVer: Bool
                if #available(macOS 15, iOS 18, *) {
                    expectedFixtureVer = (s1Fixture?["contentVersion"] as? String) == expected1
                } else {
                    expectedFixtureVer = s1Fixture?["contentVersion"] is NSNull
                }
                check("bundled fixture keeps deterministic contentVersion", expectedFixtureVer,
                      "fixture=\(String(describing: s1Fixture?["contentVersion"])) expected=\(expected1)")
                check("two sessions importing different images under agent-7 overwrite shared app:/tmp and neither reports contentVersion",
                      b1 != b2 && add1 == "agent-7" && add2 == "agent-7" && copiedBytes == b2
                      && s1Import?["contentVersion"] is NSNull && s2Import?["contentVersion"] is NSNull
                      && ch1Import?["contentVersion"] is NSNull && ch2Import?["contentVersion"] is NSNull,
                      "s1=\(String(describing: s1Import?["contentVersion"])) s2=\(String(describing: s2Import?["contentVersion"])) ch1=\(String(describing: ch1Import?["contentVersion"])) ch2=\(String(describing: ch2Import?["contentVersion"]))")
            } catch {
                check("two-session agent import setup", false, "\(error)")
            }
        } else {
            check("AgentLibrary loads fixture images", false)
        }

        // PhotoKitLibrary.copyAtomically stages beside destination and never deletes an existing file on failure.
        let fm = FileManager.default
        let copyDir = workDir.appendingPathComponent("copy", isDirectory: true)
        let dst = copyDir.appendingPathComponent("existing.jpg")
        let sentinel = Data("keep-existing-photo".utf8)
        do {
            try fm.createDirectory(at: copyDir, withIntermediateDirectories: true)
            try sentinel.write(to: dst)

            var failRes: Result<(size: Int, width: Int, height: Int, type: String), PhotoKitLibrary.CopyFailure>?
            PhotoKitLibrary.copyAtomically(to: dst, write: { staged, finish in
                try? Data("partial".utf8).write(to: staged)
                finish(NSError(domain: PHPhotosErrorDomain, code: PHPhotosError.networkAccessRequired.rawValue))
            }, done: { failRes = $0 })
            let afterNetFail = try? Data(contentsOf: dst)
            let entriesAfterNetFail = (try? fm.contentsOfDirectory(atPath: copyDir.path)) ?? []
            let gotNetErr: Bool = if case .failure(.write(let e)) = failRes {
                e.domain == PHPhotosErrorDomain && e.code == PHPhotosError.networkAccessRequired.rawValue
            } else { false }
            check("copyAtomically preserves existing destination and removes staging file on iCloud failure",
                  gotNetErr && afterNetFail == sentinel && entriesAfterNetFail == ["existing.jpg"],
                  "entries=\(entriesAfterNetFail)")

            var invalidRes: Result<(size: Int, width: Int, height: Int, type: String), PhotoKitLibrary.CopyFailure>?
            PhotoKitLibrary.copyAtomically(to: dst, write: { staged, finish in
                try? Data("not-an-image".utf8).write(to: staged)
                finish(nil)
            }, done: { invalidRes = $0 })
            let afterInvalid = try? Data(contentsOf: dst)
            let entriesAfterInvalid = (try? fm.contentsOfDirectory(atPath: copyDir.path)) ?? []
            let gotInvalid: Bool = if case .failure(.invalid) = invalidRes { true } else { false }
            check("copyAtomically preserves existing destination when staged file is not an image",
                  gotInvalid && afterInvalid == sentinel && entriesAfterInvalid == ["existing.jpg"],
                  "entries=\(entriesAfterInvalid)")

            if let fixtureBytes {
                var replaceRes: Result<(size: Int, width: Int, height: Int, type: String), PhotoKitLibrary.CopyFailure>?
                PhotoKitLibrary.copyAtomically(to: dst, write: { staged, finish in
                    finish((try? fixtureBytes.write(to: staged)) != nil ? nil : NSError(domain: "test", code: 1))
                }, done: { replaceRes = $0 })
                let replaced = try? Data(contentsOf: dst)
                let entriesAfterReplace = (try? fm.contentsOfDirectory(atPath: copyDir.path)) ?? []
                let replaceOk: Bool = if case .success(let info) = replaceRes { info.size == fixtureBytes.count && info.type == "image/jpeg" } else { false }
                check("copyAtomically replaces existing destination on valid image write",
                      replaceOk && replaced == fixtureBytes && entriesAfterReplace == ["existing.jpg"],
                      "entries=\(entriesAfterReplace)")

                let nested = copyDir.appendingPathComponent("sub/new.jpg")
                var createRes: Result<(size: Int, width: Int, height: Int, type: String), PhotoKitLibrary.CopyFailure>?
                PhotoKitLibrary.copyAtomically(to: nested, write: { staged, finish in
                    finish((try? fixtureBytes.write(to: staged)) != nil ? nil : NSError(domain: "test", code: 1))
                }, done: { createRes = $0 })
                let created = try? Data(contentsOf: nested)
                let nestedEntries = (try? fm.contentsOfDirectory(atPath: nested.deletingLastPathComponent().path)) ?? []
                let createOk: Bool = if case .success = createRes { true } else { false }
                check("copyAtomically creates missing destination in new subdirectory",
                      createOk && created == fixtureBytes && nestedEntries == ["new.jpg"],
                      "entries=\(nestedEntries)")

                let dirTarget = copyDir.appendingPathComponent("a-dir", isDirectory: true)
                try fm.createDirectory(at: dirTarget, withIntermediateDirectories: true)
                var dirRes: Result<(size: Int, width: Int, height: Int, type: String), PhotoKitLibrary.CopyFailure>?
                PhotoKitLibrary.copyAtomically(to: dirTarget, write: { staged, finish in
                    finish((try? fixtureBytes.write(to: staged)) != nil ? nil : NSError(domain: "test", code: 1))
                }, done: { dirRes = $0 })
                var isDir: ObjCBool = false
                let dirStillExists = fm.fileExists(atPath: dirTarget.path, isDirectory: &isDir) && isDir.boolValue
                let dirFailed: Bool = if case .failure(.invalid) = dirRes { true } else { false }
                check("copyAtomically refuses overwriting a directory and cleans up staging file",
                      dirFailed && dirStillExists && Set((try? fm.contentsOfDirectory(atPath: copyDir.path)) ?? []) == ["existing.jpg", "sub", "a-dir"])

                // 220-character extension: destination x.<ext> (222 bytes) succeeds because staging uses a
                // fixed-length name independent of the extension while preserving the extension on destination.
                let longExt = String(repeating: "a", count: 220)
                let longDst = copyDir.appendingPathComponent("x.\(longExt)")
                var stagedName = ""
                var stagedDir: URL?
                var longRes: Result<(size: Int, width: Int, height: Int, type: String), PhotoKitLibrary.CopyFailure>?
                PhotoKitLibrary.copyAtomically(to: longDst, write: { staged, finish in
                    stagedName = staged.lastPathComponent
                    stagedDir = staged.deletingLastPathComponent()
                    do {
                        try fixtureBytes.write(to: staged)
                        finish(nil)
                    } catch {
                        finish(error)
                    }
                }, done: { longRes = $0 })
                let longCopied = try? Data(contentsOf: longDst)
                let longOk: Bool = if case .success(let info) = longRes {
                    info.size == fixtureBytes.count && info.type == "image/jpeg"
                } else { false }
                check("copyAtomically handles a 220-character extension via fixed-length staging name and preserves destination extension",
                      longOk && stagedName.utf8.count == 41 && stagedName.hasSuffix(".tmp") && !stagedName.contains(longExt)
                      && stagedDir?.standardizedFileURL == copyDir.standardizedFileURL
                      && longDst.pathExtension == longExt && longCopied == fixtureBytes
                      && Set((try? fm.contentsOfDirectory(atPath: copyDir.path)) ?? []) == ["existing.jpg", "sub", "a-dir", "x.\(longExt)"],
                      "res=\(String(describing: longRes)) stagedLen=\(stagedName.utf8.count) stagedName=\(stagedName)")
            }
        } catch {
            check("copyAtomically setup", false, "\(error)")
        }

        // PhotoAsset.location (#3689): CLLocation normalization, invalid coordinates,
        // altitude validity, JSON serialization, and AgentLibrary EXIF GPS extraction.
        check("nil CLLocation yields nil", PhotoKitLibrary.location(nil) == nil)
        let simpleLoc = PhotoKitLibrary.location(CLLocation(latitude: 37.7749, longitude: -122.4194))
        check("CLLocation(latitude:longitude:) keeps coordinates and omits invalid altitude",
              simpleLoc == PhotoLocation(latitude: 37.7749, longitude: -122.4194, altitude: nil),
              "got \(String(describing: simpleLoc))")
        let withAlt = PhotoKitLibrary.location(CLLocation(
            coordinate: CLLocationCoordinate2D(latitude: -33.8688, longitude: 151.2093),
            altitude: 42.5, horizontalAccuracy: 5, verticalAccuracy: 3, timestamp: t1))
        check("CLLocation with non-negative verticalAccuracy preserves altitude",
              withAlt == PhotoLocation(latitude: -33.8688, longitude: 151.2093, altitude: 42.5),
              "got \(String(describing: withAlt))")
        let belowSea = PhotoKitLibrary.location(CLLocation(
            coordinate: CLLocationCoordinate2D(latitude: 31.559, longitude: 35.4732),
            altitude: -430.5, horizontalAccuracy: 10, verticalAccuracy: 4, timestamp: t1))
        check("below-sea-level altitude stays negative",
              belowSea == PhotoLocation(latitude: 31.559, longitude: 35.4732, altitude: -430.5),
              "got \(String(describing: belowSea))")
        let negZero = PhotoKitLibrary.location(CLLocation(
            coordinate: CLLocationCoordinate2D(latitude: -0.0, longitude: -0.0),
            altitude: -0.0, horizontalAccuracy: 0, verticalAccuracy: 0, timestamp: t1))
        check("-0.0 coordinates and altitude normalize to +0.0",
              negZero?.latitude == 0.0 && negZero?.latitude.sign == .plus
              && negZero?.longitude == 0.0 && negZero?.longitude.sign == .plus
              && negZero?.altitude == 0.0 && negZero?.altitude?.sign == .plus)
        let negHAcc = PhotoKitLibrary.location(CLLocation(
            coordinate: CLLocationCoordinate2D(latitude: 37.7749, longitude: -122.4194),
            altitude: 10, horizontalAccuracy: -1, verticalAccuracy: 3, timestamp: t1))
        check("negative horizontalAccuracy yields nil", negHAcc == nil)
        let invalidCoord = PhotoKitLibrary.location(CLLocation(
            coordinate: kCLLocationCoordinate2DInvalid,
            altitude: 10, horizontalAccuracy: 5, verticalAccuracy: 3, timestamp: t1))
        check("kCLLocationCoordinate2DInvalid yields nil", invalidCoord == nil)
        let nanAlt = PhotoKitLibrary.location(CLLocation(
            coordinate: CLLocationCoordinate2D(latitude: 37.7749, longitude: -122.4194),
            altitude: .nan, horizontalAccuracy: 5, verticalAccuracy: 3, timestamp: t1))
        check("non-finite altitude is omitted while coordinates stay valid",
              nanAlt == PhotoLocation(latitude: 37.7749, longitude: -122.4194, altitude: nil))

        let locAsset = PhotoKitLibrary.assetJSON(
            id: "loc-1", width: 640, height: 480, creationDate: t1, favorite: false,
            mediaSubtypes: [], burstIdentifier: nil, hasAdjustments: false,
            modificationDate: t1, adjustmentTimestamp: nil, supportsContentVersion: true,
            location: withAlt)
        let locData = try? JSONSerialization.data(withJSONObject: ["assets": [locAsset], "cursor": NSNull()])
        let locDecoded = locData.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
            .flatMap { ($0["assets"] as? [[String: Any]])?.first?["location"] as? [String: Any] }
        check("PhotoKitLibrary.assetJSON serializes location cleanly",
              (locDecoded?["latitude"] as? Double) == -33.8688
              && (locDecoded?["longitude"] as? Double) == 151.2093
              && (locDecoded?["altitude"] as? Double) == 42.5,
              "got \(String(describing: locDecoded))")

        // AgentLibrary reads EXIF GPS on added geotagged JPEGs and emits null when absent.
        func jpegWithGPS(_ gps: [CFString: Any]?) -> Data? {
            let out = NSMutableData()
            guard let src = CGImageSourceCreateWithURL(
                URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
                    .appendingPathComponent("fixture/agent-1.jpg") as CFURL, nil),
                  let cg = CGImageSourceCreateImageAtIndex(src, 0, nil),
                  let dest = CGImageDestinationCreateWithData(out, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
            let props: [CFString: Any] = gps.map { [kCGImagePropertyGPSDictionary: $0] } ?? [:]
            CGImageDestinationAddImage(dest, cg, props as CFDictionary)
            return CGImageDestinationFinalize(dest) ? (out as Data) : nil
        }
        let locAgentDir = workDir.appendingPathComponent("agent-loc", isDirectory: true)
        let locCtx = ExactPackageContext(
            agent: true, session: "loc", temporary: locAgentDir,
            changed: { _ in }, log: { _ in }, now: { 0 },
            file: { path in
                guard path.hasPrefix("app:/tmp/") else { return nil }
                return locAgentDir.appendingPathComponent(String(path.dropFirst("app:/tmp/".count)))
            })
        let locMod = PhotosModule(context: locCtx)
        locMod.preferred(["photoLibraryStatus": ["access": "full"]])
        func callLoc(_ name: String, _ args: [String: Any]) -> [String: Any] {
            var out: [String: Any] = [:]
            locMod.later(name, args, preferred: nil) { out = $0 }
            return out
        }
        if let sfBytes = jpegWithGPS([
            kCGImagePropertyGPSLatitude: 37.7749, kCGImagePropertyGPSLatitudeRef: "N",
            kCGImagePropertyGPSLongitude: 122.4194, kCGImagePropertyGPSLongitudeRef: "W",
            kCGImagePropertyGPSAltitude: 15.5, kCGImagePropertyGPSAltitudeRef: 0,
        ]), let deadSeaBytes = jpegWithGPS([
            kCGImagePropertyGPSLatitude: 31.559, kCGImagePropertyGPSLatitudeRef: "N",
            kCGImagePropertyGPSLongitude: 35.4732, kCGImagePropertyGPSLongitudeRef: "E",
            kCGImagePropertyGPSAltitude: 430.5, kCGImagePropertyGPSAltitudeRef: 1,
        ]), let noAltBytes = jpegWithGPS([
            kCGImagePropertyGPSLatitude: 33.8688, kCGImagePropertyGPSLatitudeRef: "S",
            kCGImagePropertyGPSLongitude: 151.2093, kCGImagePropertyGPSLongitudeRef: "E",
        ]) {
            let sfFile = locAgentDir.appendingPathComponent("sf.jpg")
            let deadFile = locAgentDir.appendingPathComponent("dead.jpg")
            let sydFile = locAgentDir.appendingPathComponent("syd.jpg")
            try? FileManager.default.createDirectory(at: locAgentDir, withIntermediateDirectories: true)
            try? sfBytes.write(to: sfFile)
            try? deadSeaBytes.write(to: deadFile)
            try? noAltBytes.write(to: sydFile)
            let tok0 = callLoc("photoChanges", [:])["token"] as? String ?? ""
            let sfId = callLoc("addToPhotoLibrary", ["path": "app:/tmp/sf.jpg"])["asset"] as? String
            let deadId = callLoc("addToPhotoLibrary", ["path": "app:/tmp/dead.jpg"])["asset"] as? String
            let sydId = callLoc("addToPhotoLibrary", ["path": "app:/tmp/syd.jpg"])["asset"] as? String
            let listed = callLoc("photoAssets", ["limit": 20])["assets"] as? [[String: Any]] ?? []
            let changed = callLoc("photoChanges", ["since": tok0])["added"] as? [[String: Any]] ?? []
            let byId = Dictionary(uniqueKeysWithValues: listed.compactMap { a in (a["id"] as? String).map { ($0, a) } })
            let chById = Dictionary(uniqueKeysWithValues: changed.compactMap { a in (a["id"] as? String).map { ($0, a) } })
            let sfLoc = sfId.flatMap { byId[$0]?["location"] as? [String: Any] }
            let sfChLoc = sfId.flatMap { chById[$0]?["location"] as? [String: Any] }
            let deadLoc = deadId.flatMap { byId[$0]?["location"] as? [String: Any] }
            let sydLoc = sydId.flatMap { byId[$0]?["location"] as? [String: Any] }
            let fixLoc = byId["agent-1"]?["location"]
            check("AgentLibrary reads GPS + positive altitude from EXIF in photoAssets and photoChanges",
                  abs((sfLoc?["latitude"] as? Double ?? 0) - 37.7749) < 1e-4
                  && abs((sfLoc?["longitude"] as? Double ?? 0) - (-122.4194)) < 1e-4
                  && abs((sfLoc?["altitude"] as? Double ?? 0) - 15.5) < 1e-3
                  && abs((sfChLoc?["latitude"] as? Double ?? 0) - 37.7749) < 1e-4
                  && abs((sfChLoc?["longitude"] as? Double ?? 0) - (-122.4194)) < 1e-4,
                  "sfLoc=\(String(describing: sfLoc)) sfChLoc=\(String(describing: sfChLoc))")
            check("AgentLibrary reads GPS + below-sea-level altitude from EXIF",
                  abs((deadLoc?["latitude"] as? Double ?? 0) - 31.559) < 1e-4
                  && abs((deadLoc?["longitude"] as? Double ?? 0) - 35.4732) < 1e-4
                  && abs((deadLoc?["altitude"] as? Double ?? 0) - (-430.5)) < 1e-3,
                  "deadLoc=\(String(describing: deadLoc))")
            check("AgentLibrary reads GPS with nil altitude and emits null on fixtures without GPS",
                  abs((sydLoc?["latitude"] as? Double ?? 0) - (-33.8688)) < 1e-4
                  && abs((sydLoc?["longitude"] as? Double ?? 0) - 151.2093) < 1e-4
                  && sydLoc?["altitude"] is NSNull
                  && fixLoc is NSNull,
                  "sydLoc=\(String(describing: sydLoc)) fixLoc=\(String(describing: fixLoc))")
        } else {
            check("generate EXIF GPS JPEGs for AgentLibrary test", false)
        }

        // AgentLibrary.add uses a monotonic id past the highest loaded fixture number even when earlier fixtures are missing.
        if let fixtureBytes {
            let partialFixtures = workDir.appendingPathComponent("partial-fixtures", isDirectory: true)
            let partialAdds = workDir.appendingPathComponent("partial-adds", isDirectory: true)
            do {
                try FileManager.default.createDirectory(at: partialFixtures, withIntermediateDirectories: true)
                try fixtureBytes.write(to: partialFixtures.appendingPathComponent("agent-6.jpg"))
                let partial = AgentLibrary(fixtures: partialFixtures)
                partial.access = "full"
                let added1 = partial.add(fixtureBytes, directory: partialAdds, now: 100)
                let added2 = partial.add(fixtureBytes, directory: partialAdds, now: 200)
                check("partial fixtures starting at agent-6 allocate agent-7 and agent-8 without collision",
                      partial.assets.map(\.id) == ["agent-6", "agent-7", "agent-8"]
                      && added1?.id == "agent-7" && added2?.id == "agent-8",
                      "ids=\(partial.assets.map(\.id))")
            } catch {
                check("partial fixtures monotonic id setup", false, "\(error)")
            }
        }

        return failures
    }
}
