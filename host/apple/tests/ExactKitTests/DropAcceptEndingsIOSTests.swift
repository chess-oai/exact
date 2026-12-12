// @ref LLP 1094.002 D2, D4 — a file ending in `dropAccept` on UIKit: an item provider gives its file's
// name only with the file, so a file hovers as copy over a node that lists an ending, and the drop
// decides it by the name of the file UIKit loads, before it is copied and minted.
#if os(iOS)
import UIKit
import UniformTypeIdentifiers
import XCTest
@testable import ExactDragIn
@testable import ExactKit

final class DropAcceptEndingsIOSTests: XCTestCase {
    private var sessions: [ExactSession] = []
    private var windows: [UIWindow] = []
    private var folder: URL!
    private let quiet = QuietDropDelegate()
    private lazy var interaction = UIDropInteraction(delegate: quiet)

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("ios-drop-endings-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDown() {
        for session in sessions { session.destroy() }
        sessions = []
        for win in windows { win.isHidden = true }
        windows = []
        try? FileManager.default.removeItem(at: folder)
        super.tearDown()
    }

    /// Another app's file provider of `name` as `type`, open in place (as Files offers) or copied
    private func provider(_ name: String, _ type: UTType, inPlace: Bool = false, suggestedName: String? = nil) throws -> NSItemProvider {
        let place = folder.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
        let url = place.appendingPathComponent(name)
        try Data("id,amount\n1,10\n".utf8).write(to: url)
        return provider(url: url, type, inPlace: inPlace, suggestedName: suggestedName)
    }

    private func provider(url: URL, _ type: UTType, inPlace: Bool = false, suggestedName: String? = nil) -> NSItemProvider {
        let provider = NSItemProvider()
        provider.suggestedName = suggestedName
        provider.registerFileRepresentation(forTypeIdentifier: type.identifier, fileOptions: inPlace ? [.openInPlace] : [], visibility: .all) { done in
            done(url, inPlace, nil)
            return nil
        }
        return provider
    }

    /// A FileProvider-style open-in-place provider: delivers the original URL in place from
    /// `loadInPlaceFileRepresentation`, while `loadFileRepresentation` keeps Foundation's copying behavior
    private func inPlaceFileProvider(_ name: String, _ type: UTType, suggestedName: String?) throws -> NSItemProvider {
        let place = folder.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
        let url = place.appendingPathComponent(name)
        try Data("id,amount\n1,10\n".utf8).write(to: url)
        return InPlaceFileProvider(url: url, type: type, suggestedName: suggestedName)
    }

    func testAnEndingHoversAsCopyAndTheLoadedFilesNameDecidesTheDrop() throws {
        let planPath = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_DRAG_WIRE_PLAN"], "build.mjs compiles drag-wire.contract")
        let session = ExactApp.shared.makeSession(label: "ios-drop-endings")
        sessions.append(session)
        let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        win.makeKeyAndVisible()
        windows.append(win)
        let p = session.presenter
        p.viewport.frame = win.bounds
        win.addSubview(p.viewport)
        XCTAssertNil(session.boot(plan: try Data(contentsOf: URL(fileURLWithPath: planPath)), size: win.bounds.size).error)
        let zone = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "target" })
        p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": ".csv"]]]))
        var heard: [(kind: UInt32, payload: String)] = []
        let runner = p.onClipboard
        p.onClipboard = { id, kind, line in
            if kind == 55 || kind == 56 {
                heard.append((kind, line.split(separator: "\n").last.map(String.init) ?? ""))
            }
            runner?(id, kind, line)
        }
        let dropRunner = p.onDrop
        p.onDrop = { id, line in
            heard.append((38, line.split(separator: "\n").last.map(String.init) ?? ""))
            return dropRunner?(id, line) ?? true
        }
        let drag = try XCTUnwrap(p.dragIn as? DropTarget), drops = try XCTUnwrap(drag.drops)
        let center = zone.convert(CGPoint(x: zone.bounds.midX, y: zone.bounds.midY), to: nil)

        /// Drops `provider` on the zone: it hovers as copy, and `expectedName` arrives alone in `e.files` with no
        /// text, or, with none, the zone hears `dragleave`; `expectedTypes` is `e.types` at `dragenter` and after
        func drop(_ provider: NSItemProvider, expectedName: String?, expectedTypes: [String]? = nil, _ what: String) {
            heard = []
            let dropped = MockDropSession([provider], at: center)
            let op = drops.dropInteraction(interaction, sessionDidUpdate: dropped).operation
            XCTAssertEqual(op, .copy, what)
            guard op == .copy else {
                drops.dropInteraction(interaction, sessionDidEnd: dropped)
                return
            }
            if let expectedTypes {
                let enterTypes = heard.first { $0.kind == 55 }.flatMap {
                    (try? JSONSerialization.jsonObject(with: Data($0.payload.utf8))) as? [String]
                }
                XCTAssertEqual(enterTypes, expectedTypes, "\(what) dragenter types: \(heard)")
            }
            heard = []
            drops.dropInteraction(interaction, performDrop: dropped)
            waitFor("the drop of \(what) lands") { drag.waiting.isEmpty && !heard.isEmpty }
            drops.dropInteraction(interaction, sessionDidEnd: dropped)
            XCTAssertEqual(heard.count, 1, "\(what): \(heard)")
            guard let first = heard.first else { return }
            if let expectedName {
                XCTAssertEqual(first.kind, 38, "\(what): \(heard)")
                guard first.kind == 38,
                      let parsed = (try? JSONSerialization.jsonObject(with: Data(first.payload.utf8))) as? [Any],
                      parsed.count == 5 else { return }
                let files = parsed[0] as? [String] ?? []
                let text = parsed[1] as? String
                let types = parsed[3] as? [String]
                XCTAssertEqual(files.count, 1, "\(what): \(heard)")
                XCTAssertEqual(files.first?.hasSuffix("/\(expectedName)"), true, "\(what): \(heard)")
                XCTAssertEqual(text, "", "\(what) text: \(heard)")
                if let expectedTypes { XCTAssertEqual(types, expectedTypes, "\(what) drop types: \(heard)") }
            } else {
                XCTAssertEqual(first.kind, 56, "\(what): \(heard)")
                if let expectedTypes {
                    let leaveTypes = (try? JSONSerialization.jsonObject(with: Data(first.payload.utf8))) as? [String]
                    XCTAssertEqual(leaveTypes, expectedTypes, "\(what) dragleave types: \(heard)")
                }
            }
        }

        // A JPEG named `photo.jpg` and data named `rows.csv`, neither typed as a CSV: each hovers as copy, its
        // name unseen, and the drop takes the CSV alone, by the name of the file UIKit loads
        drop(try provider("photo.jpg", .jpeg), expectedName: nil, expectedTypes: ["files", "image/jpeg"], "photo.jpg over .csv")
        drop(try provider("rows.csv", .data), expectedName: "rows.csv", expectedTypes: ["files"], "rows.csv over .csv")

        // Without an ending (`files`), a file offered in place arrives as UIKit's copy, named from `suggestedName`
        // and its type (`photo.jpeg`); under an ending it is read in place and keeps its own name (`photo.jpg`, `backup.tar.gz`)
        p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": "files"]]]))
        drop(try inPlaceFileProvider("photo.jpg", .jpeg, suggestedName: "photo"), expectedName: "photo.jpeg", "openInPlace photo.jpg over files")
        p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": ".jpg"]]]))
        drop(try inPlaceFileProvider("photo.jpg", .jpeg, suggestedName: "photo"), expectedName: "photo.jpg", "openInPlace photo.jpg over .jpg")
        // An in-place request whose provider falls back to a copy (`isInPlace = false`) with an extensionless
        // `suggestedName` receives Foundation's temporary copy (`photo.jpeg`), so `.jpg` refuses it while `.jpeg` takes it
        drop(try provider("photo.jpg", .jpeg, inPlace: true, suggestedName: "photo"), expectedName: nil, "in-place fallback copy photo.jpg over .jpg")
        p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": ".jpeg"]]]))
        drop(try provider("photo.jpg", .jpeg, inPlace: true, suggestedName: "photo"), expectedName: "photo.jpeg", "in-place fallback copy photo.jpg over .jpeg")
        p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": ".tar.gz"]]]))
        drop(try inPlaceFileProvider("backup.tar.gz", .gzip, suggestedName: "backup"), expectedName: "backup.tar.gz", "openInPlace backup.tar.gz")
        drop(try provider("backup.tar.gz", .gzip, suggestedName: "backup.tar.gz"), expectedName: "backup.tar.gz", "copy-only backup.tar.gz with full suggestedName")
        // A copy-only provider (`fileOptions: []`) with an extensionless `suggestedName` is copied by Foundation
        // under the type's preferred extension (`backup.gz`) before the callback runs, so `.tar.gz` refuses it
        // with `dragleave` while `.gz` delivers `backup.gz`
        drop(try provider("backup.tar.gz", .gzip, suggestedName: "backup"), expectedName: nil, "copy-only backup.tar.gz with extensionless suggestedName over .tar.gz")
        p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": ".gz"]]]))
        drop(try provider("backup.tar.gz", .gzip, suggestedName: "backup"), expectedName: "backup.gz", "copy-only backup.tar.gz with extensionless suggestedName over .gz")
        // A symbolic link is decided by the type and name of the file it points to, the file that is copied and minted
        let symDir = folder.appendingPathComponent("symlinks", isDirectory: true)
        try FileManager.default.createDirectory(at: symDir, withIntermediateDirectories: true)
        let txtTarget = symDir.appendingPathComponent("notes.txt")
        let csvTarget = symDir.appendingPathComponent("rows.csv")
        try Data("notes".utf8).write(to: txtTarget)
        try Data("id,amount\n1,10\n".utf8).write(to: csvTarget)
        let csvLinkToTxt = symDir.appendingPathComponent("link.csv")
        let plainLinkToCsv = symDir.appendingPathComponent("latest")
        let brokenCsvLink = symDir.appendingPathComponent("broken.csv")
        try FileManager.default.createSymbolicLink(at: csvLinkToTxt, withDestinationURL: txtTarget)
        try FileManager.default.createSymbolicLink(at: plainLinkToCsv, withDestinationURL: csvTarget)
        try FileManager.default.createSymbolicLink(at: brokenCsvLink, withDestinationURL: symDir.appendingPathComponent("missing.txt"))

        // The issue's CSV typed as an Excel sheet: offered in place, as Files offers it, it keeps its name and is taken;
        // copied, UIKit names it from `suggestedName` and the type's extension (`rows.csv.xls`), which `.csv` refuses
        let excel = try XCTUnwrap(UTType("com.microsoft.excel.xls"))
        for accept in ["text/csv,.csv", ".csv"] {
            p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": accept]]]))
            drop(try provider("rows.csv", .commaSeparatedText, inPlace: true, suggestedName: "rows"), expectedName: "rows.csv", expectedTypes: ["files", "text/csv"], "openInPlace rows.csv over \(accept)")
            drop(try inPlaceFileProvider("rows.csv", excel, suggestedName: "rows.csv"), expectedName: "rows.csv",
                 expectedTypes: ["application/vnd.ms-excel", "files"], "openInPlace rows.csv typed as an Excel sheet over \(accept)")
            drop(try provider("rows.csv", excel, suggestedName: "rows.csv"), expectedName: nil, "copy-only rows.csv typed as an Excel sheet over \(accept)")
            let plainString = MockDropSession([NSItemProvider(object: "id,amount\n1,10\n" as NSString)], at: center)
            XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: plainString).operation, .forbidden, "plain string over \(accept)")
            drops.dropInteraction(interaction, sessionDidEnd: plainString)
            drop(InPlaceFileProvider(url: csvLinkToTxt, type: .data, suggestedName: nil), expectedName: nil, "in-place symlink link.csv -> notes.txt over \(accept)")
            drop(provider(url: csvLinkToTxt, .data, inPlace: true), expectedName: nil, "symlink link.csv -> notes.txt over \(accept)")
            drop(InPlaceFileProvider(url: plainLinkToCsv, type: .data, suggestedName: nil), expectedName: "rows.csv", "in-place symlink latest -> rows.csv over \(accept)")
            drop(provider(url: plainLinkToCsv, .data, inPlace: true), expectedName: "rows.csv", "symlink latest -> rows.csv over \(accept)")
            drop(InPlaceFileProvider(url: brokenCsvLink, type: .data, suggestedName: nil), expectedName: nil, "broken symlink broken.csv over \(accept)")
        }

        // Another app's copy-only CSV is a file, though the iOS 27 SDK puts its type in plain text's tree, and a
        // dragged string, which registers plain text alone, is not: `rows.csv` arrives and the string is refused
        for accept in ["text/csv,.csv", "text/csv", ".csv", "files"] {
            p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": accept]]]))
            drop(try provider("rows.csv", .commaSeparatedText), expectedName: "rows.csv", "copy-only rows.csv over \(accept)")
            let plainString = MockDropSession([NSItemProvider(object: "id,amount\n1,10\n" as NSString)], at: center)
            XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: plainString).operation, .forbidden, "plain string over \(accept)")
            drops.dropInteraction(interaction, sessionDidEnd: plainString)
        }

        // A file type, as an ending does, reads the file a link points to: under `text/csv`, `link.csv` to
        // `notes.txt` is refused and `latest` to `rows.csv` arrives as `rows.csv`
        p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": "text/csv"]]]))
        drop(ScriptedFileProvider([(.commaSeparatedText, .now(csvLinkToTxt))], inPlace: true), expectedName: nil, "link.csv -> notes.txt over text/csv")
        drop(ScriptedFileProvider([(.commaSeparatedText, .now(plainLinkToCsv))], inPlace: true), expectedName: "rows.csv", "latest -> rows.csv over text/csv")

        p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": ".xls"]]]))
        drop(try provider("rows.csv", excel, suggestedName: "rows.csv"), expectedName: "rows.csv.xls", "copy-only rows.csv typed as an Excel sheet over .xls")

        p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": ".csv"]]]))

        // A folder, though named like a CSV, has no name an ending matches: it is refused as it hovers
        let csvFolder = folder.appendingPathComponent("data.csv", isDirectory: true)
        try FileManager.default.createDirectory(at: csvFolder, withIntermediateDirectories: true)
        let folderProvider = NSItemProvider()
        folderProvider.registerFileRepresentation(forTypeIdentifier: UTType.folder.identifier, fileOptions: [], visibility: .all) { done in
            done(csvFolder, false, nil)
            return nil
        }
        let folderDrag = MockDropSession([folderProvider], at: center)
        XCTAssertEqual(drops.dropInteraction(interaction, sessionDidUpdate: folderDrag).operation, .forbidden)
        drops.dropInteraction(interaction, sessionDidEnd: folderDrag)

        // Adding an ending must never cancel a valid MIME match: an extensionless PNG named `scan`
        // offered in place as `public.png` arrives as `scan.png` under both `image/png` and `image/png,.csv`
        for accept in ["image/png", "image/png,.csv"] {
            p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": accept]]]))
            drop(try inPlaceFileProvider("scan", .png, suggestedName: "scan"), expectedName: "scan.png",
                 expectedTypes: ["files", "image/png"], "in-place extensionless PNG scan over \(accept)")
        }
        // Under `image/png,.csv`, an in-place CSV typed as Excel still uses the in-place name for `.csv`
        p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": "image/png,.csv"]]]))
        drop(try inPlaceFileProvider("rows.csv", excel, suggestedName: "rows.csv"), expectedName: "rows.csv",
             expectedTypes: ["application/vnd.ms-excel", "files"], "in-place Excel-typed rows.csv over image/png,.csv")

        // A provider offering a JPEG and then a PNG: `image/png` loads the PNG alone; `.png` loads both and takes
        // the PNG; `.jpeg,.png` takes the JPEG, first in provider order, even when the PNG arrives first
        func jpegThenPngProvider(pngFirst: Bool = false) throws -> ScriptedFileProvider {
            let place = folder.appendingPathComponent(UUID().uuidString, isDirectory: true)
            try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
            let jpgURL = place.appendingPathComponent("photo.jpeg")
            let pngURL = place.appendingPathComponent("photo.png")
            try Data("jpg".utf8).write(to: jpgURL)
            try Data("png".utf8).write(to: pngURL)
            let multi = ScriptedFileProvider([(.jpeg, pngFirst ? .held(jpgURL) : .now(jpgURL)), (.png, .now(pngURL))])
            if pngFirst {
                // The JPEG arrives once the PNG's handler has returned, its outcome already on the main queue
                multi.delivered = { [unowned multi] type in if type == .png { multi.release(.jpeg) } }
            }
            return multi
        }

        for accept in ["image/png", ".png"] {
            p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": accept]]]))
            drop(try jpegThenPngProvider(), expectedName: "photo.png",
                 expectedTypes: ["files", "image/jpeg", "image/png"], "JPEG+PNG provider over \(accept)")
        }
        p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": ".jpeg,.png"]]]))
        drop(try jpegThenPngProvider(pngFirst: true), expectedName: "photo.jpeg",
             expectedTypes: ["files", "image/jpeg", "image/png"], "JPEG+PNG provider, the PNG first, over .jpeg,.png")

        // When two representations are taken, the runner-up's copy is removed before `done` runs
        let cleanupExp = expectation(description: "runner-up staged copy cleaned")
        let bothRule = DragAccept.parseDropAcceptBound(".jpeg,.png").rule
        DropItems.read([try jpegThenPngProvider(pngFirst: true)], rule: bothRule, log: { _ in }) { files, _, _, _, stagingDir in
            XCTAssertEqual(files.map(\.lastPathComponent), ["photo.jpeg"])
            let dirs = (try? FileManager.default.contentsOfDirectory(atPath: stagingDir.path)) ?? []
            XCTAssertEqual(dirs.count, 1, "only the winning candidate's staged copy remains: \(dirs)")
            try? FileManager.default.removeItem(at: stagingDir)
            cleanupExp.fulfill()
        }
        wait(for: [cleanupExp], timeout: 5)

        let scriptPlace = folder.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: scriptPlace, withIntermediateDirectories: true)
        let scriptCsv = scriptPlace.appendingPathComponent("rows.csv")
        let scriptPng = scriptPlace.appendingPathComponent("scan.png")
        try Data("a,b\n1,2\n".utf8).write(to: scriptCsv)
        try Data("png".utf8).write(to: scriptPng)

        // A representation a listed type matches that fails to load gives way to a later one the ending takes
        p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": "image/png,.csv"]]]))
        drop(ScriptedFileProvider([(.png, .fails), (.data, .now(scriptCsv))]), expectedName: "rows.csv",
             "a PNG that fails to load, then rows.csv, over image/png,.csv")

        // An item settles once its first taken representation and every one before it have reported: a later
        // one still loading neither holds the drop back nor stays, its load cancelled and its late copy removed
        let early = ScriptedFileProvider([(.data, .now(scriptCsv)), (.png, .held(scriptPng))])
        let earlyLanded = expectation(description: "the drop lands while the PNG still loads")
        DropItems.read([early], rule: DragAccept.parseDropAcceptBound("image/png,.csv").rule, log: { _ in }) { files, _, _, _, stagingDir in
            XCTAssertEqual(files.map(\.lastPathComponent), ["rows.csv"])
            XCTAssertEqual(early.loads[UTType.png.identifier]?.isCancelled, true, "the PNG's load is cancelled")
            early.delivered = { _ in
                let left = (try? FileManager.default.contentsOfDirectory(atPath: stagingDir.path)) ?? []
                XCTAssertEqual(left.count, 1, "the PNG that arrived late left no copy: \(left)")
                try? FileManager.default.removeItem(at: stagingDir)
                earlyLanded.fulfill()
            }
            early.release(.png)
        }
        wait(for: [earlyLanded], timeout: 5)

        // Mixed in-place multi-rep provider: `public.data` (`rows.csv`) followed by `public.png` (extensionless `scan`)
        // under `image/png,.csv` delivers `rows.csv` (first match in provider order); when the first is `notes.txt`,
        // falls through to the MIME match and delivers `scan.png`
        let mixedPlace = folder.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: mixedPlace, withIntermediateDirectories: true)
        let mixedCsv = mixedPlace.appendingPathComponent("rows.csv")
        let mixedTxt = mixedPlace.appendingPathComponent("notes.txt")
        let mixedScan = mixedPlace.appendingPathComponent("scan")
        try Data("a,b\n1,2\n".utf8).write(to: mixedCsv)
        try Data("notes".utf8).write(to: mixedTxt)
        try Data("png".utf8).write(to: mixedScan)
        p.apply(wireBatch([["op": "props", "id": zone.id, "set": ["dropAccept": "image/png,.csv"]]]))
        drop(MultiInPlaceProvider(entries: [(UTType.data, mixedCsv), (UTType.png, mixedScan)], suggestedName: "scan"),
             expectedName: "rows.csv", "in-place rows.csv + extensionless scan over image/png,.csv")
        drop(MultiInPlaceProvider(entries: [(UTType.data, mixedTxt), (UTType.png, mixedScan)], suggestedName: "scan"),
             expectedName: "scan.png", "in-place notes.txt + extensionless scan over image/png,.csv")
    }
}

/// A provider whose representations load as the test scripts them, through `loadFileRepresentation` and
/// `loadInPlaceFileRepresentation` alike: at once on another queue, held until `release`, or failing. It keeps
/// each load's progress, runs `delivered` on the main queue once a representation's handler has returned, and
/// stays alive until then, as a provider does while it loads.
private final class ScriptedFileProvider: NSItemProvider {
    enum Load { case now(URL), held(URL), fails }
    private let script: [String: (type: UTType, load: Load)]
    private var held: [String: (URL?, (any Error)?) -> Void] = [:]
    private(set) var loads: [String: Progress] = [:]
    var delivered: (UTType) -> Void = { _ in }

    init(_ entries: [(UTType, Load)], inPlace: Bool = false) {
        script = Dictionary(uniqueKeysWithValues: entries.map { ($0.0.identifier, (type: $0.0, load: $0.1)) })
        super.init()
        for (type, _) in entries {
            registerFileRepresentation(forTypeIdentifier: type.identifier, fileOptions: inPlace ? [.openInPlace] : [], visibility: .all) { done in
                XCTFail("\(type.identifier) loads through the provider's override")
                done(nil, false, nil)
                return nil
            }
        }
    }

    override func loadFileRepresentation(forTypeIdentifier typeIdentifier: String, completionHandler: @escaping (URL?, (any Error)?) -> Void) -> Progress {
        start(typeIdentifier, completionHandler)
    }

    override func loadInPlaceFileRepresentation(forTypeIdentifier typeIdentifier: String, completionHandler: @escaping (URL?, Bool, (any Error)?) -> Void) -> Progress {
        start(typeIdentifier) { url, error in completionHandler(url, url != nil, error) }
    }

    private func start(_ typeIdentifier: String, _ handler: @escaping (URL?, (any Error)?) -> Void) -> Progress {
        dispatchPrecondition(condition: .onQueue(.main))
        let progress = Progress(totalUnitCount: 1)
        loads[typeIdentifier] = progress
        guard let (type, load) = script[typeIdentifier] else {
            XCTFail("\(typeIdentifier) is not scripted")
            return progress
        }
        switch load {
        case .now(let url): deliver(type, url, handler)
        case .held: held[typeIdentifier] = handler
        case .fails: deliver(type, nil, handler)
        }
        return progress
    }

    private func deliver(_ type: UTType, _ url: URL?, _ handler: @escaping (URL?, (any Error)?) -> Void) {
        DispatchQueue.global().async {
            handler(url, url == nil ? CocoaError(.fileReadUnknown) : nil)
            DispatchQueue.main.async { self.delivered(type) }
        }
    }

    /// Delivers the held representation of `type`
    func release(_ type: UTType) {
        guard let handler = held.removeValue(forKey: type.identifier), case .held(let url)? = script[type.identifier]?.load else {
            return XCTFail("\(type.identifier) is not held")
        }
        deliver(type, url, handler)
    }
}

private final class MultiInPlaceProvider: NSItemProvider {
    private let byType: [String: URL]
    init(entries: [(UTType, URL)], suggestedName: String?) {
        self.byType = Dictionary(uniqueKeysWithValues: entries.map { ($0.0.identifier, $0.1) })
        super.init()
        self.suggestedName = suggestedName
        for (type, url) in entries {
            registerFileRepresentation(forTypeIdentifier: type.identifier, fileOptions: [.openInPlace], visibility: .all) { done in
                done(url, true, nil)
                return nil
            }
        }
    }
    override func loadInPlaceFileRepresentation(forTypeIdentifier typeIdentifier: String, completionHandler: @escaping (URL?, Bool, (any Error)?) -> Void) -> Progress {
        let url = byType[typeIdentifier]
        DispatchQueue.global().async { completionHandler(url, true, nil) }
        return Progress(totalUnitCount: 1)
    }
}

private final class InPlaceFileProvider: NSItemProvider {
    private let fileURL: URL
    init(url: URL, type: UTType, suggestedName: String?) {
        self.fileURL = url
        super.init()
        self.suggestedName = suggestedName
        registerFileRepresentation(forTypeIdentifier: type.identifier, fileOptions: [.openInPlace], visibility: .all) { done in
            done(url, true, nil)
            return nil
        }
    }
    override func loadInPlaceFileRepresentation(forTypeIdentifier typeIdentifier: String, completionHandler: @escaping (URL?, Bool, (any Error)?) -> Void) -> Progress {
        DispatchQueue.global().async { [fileURL] in completionHandler(fileURL, true, nil) }
        return Progress(totalUnitCount: 1)
    }
}
#endif
