// @ref LLP 1094.002 D2, D4 — a file ending in `dropAccept` on AppKit: a dragged file URL's name is
// read while the drag moves, so a file whose name does not end with a listed ending is refused as it
// hovers; a promise names its files only as they arrive, so it hovers as copy and each arriving file is
// decided by its name and its types before it is minted.
#if os(macOS)
import AppKit
import UniformTypeIdentifiers
import XCTest
@testable import ExactKit

final class DropAcceptEndingsMacTests: XCTestCase {
    private var sessions: [ExactSession] = []
    private var windows: [NSWindow] = []
    private var boards: [NSPasteboard] = []
    private var folder: URL!

    /// The issue's import zone, which counts the files it takes, one of endings alone, and one beside a file type
    private let zones = """
    component App
      state taken = 0
      state lastFiles = ""
      action took(e: DragEvent)
        taken = taken + e.files.length
        lastFiles = e.files.map(f => f.path).join(",")
      view
        main
          view testId="zone" drop=took dropAccept="text/csv,.csv" width="12rem" height="3rem"
            text "Drop a CSV"
          view testId="endings" drop=took dropAccept=".csv" width="12rem" height="3rem"
            text "Drop a CSV"
          view testId="pdfs" drop=took dropAccept="application/pdf,.csv" width="12rem" height="3rem"
            text "Drop a PDF or a CSV"
          view testId="pkgMime" drop=took dropAccept="application/x-ibooks-folder" width="12rem" height="3rem"
            text "Drop an iBooks package"
          view testId="pkgAndCsv" drop=took dropAccept="application/x-ibooks-folder,.csv" width="12rem" height="3rem"
            text "Drop an iBooks package or CSV"
          view testId="pkgEnding" drop=took dropAccept=".ibooks" width="12rem" height="3rem"
            text "Drop an .ibooks file"
          view testId="filesAndCsv" drop=took dropAccept="files,.csv" width="12rem" height="3rem"
            text "Drop any file or CSV"
          view testId="filesOnly" drop=took dropAccept="files" width="12rem" height="3rem"
            text "Drop any file"
          view testId="csvType" drop=took dropAccept="text/csv" width="12rem" height="3rem"
            text "Drop a CSV file"
          text `${taken}`

    """

    override func setUpWithError() throws {
        _ = NSApplication.shared
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("mac-drop-endings-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDown() {
        FileDrag.ended()
        for session in sessions { session.destroy() }
        sessions = []
        for window in windows { window.close() }
        windows = []
        for board in boards { board.releaseGlobally() }
        boards = []
        try? FileManager.default.removeItem(at: folder)
        super.tearDown()
    }

    /// A file in a folder of its own, as two names that differ only in case need on a volume that folds case
    private func file(_ name: String) throws -> URL {
        let place = folder.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
        let url = place.appendingPathComponent(name)
        try Data("id,amount\n1,10\n".utf8).write(to: url)
        return url
    }

    /// A pasteboard item carrying `url` as a file URL, a file promise, or both
    private func item(_ url: URL? = nil, promise: Bool = false) -> NSPasteboardItem {
        let item = NSPasteboardItem()
        if promise, let type = NSFilePromiseReceiver.readableDraggedTypes.first { item.setData(Data(), forType: .init(type)) }
        if let url { item.setString(url.absoluteString, forType: .fileURL) }
        return item
    }

    private func board(_ items: [NSPasteboardItem]) -> NSPasteboard {
        let board = NSPasteboard(name: .init("exact-endings-mac-\(UUID().uuidString)"))
        boards.append(board)
        board.clearContents()
        board.writeObjects(items)
        return board
    }

    /// The session, its window and clip view, and the window point at the middle of each zone by test id
    private func boot() throws -> (ExactSession, NSWindow, DropClipView, (String) throws -> NSPoint) {
        let dir = folder.appendingPathComponent("app-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try zones.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        let errors = Pipe()
        compiler.standardError = errors
        try compiler.run()
        let said = String(decoding: errors.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0, said)
        let session = ExactApp.shared.makeSession(label: "drop-endings-mac-\(UUID().uuidString)")
        sessions.append(session)
        let size = CGSize(width: 480, height: 520)
        let win = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .closable], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        windows.append(win)
        let view = ExactView(session: session)
        view.frame = NSRect(origin: .zero, size: size)
        win.contentView = NSView(frame: view.frame)
        win.contentView?.addSubview(view)
        XCTAssertNil(session.boot(plan: try Data(contentsOf: dir.appendingPathComponent("app.plan")), size: size).error)
        win.layoutIfNeeded()
        let clip = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
        return (session, win, clip, { testId in
            let zone = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == testId })
            return zone.convert(NSPoint(x: zone.bounds.midX, y: zone.bounds.midY), to: nil)
        })
    }

    private func slot(_ session: ExactSession, _ name: String) throws -> Any? {
        let state = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(session.agent(#"{"op":"state"}"#).utf8)) as? [String: Any])
        return (state["slots"] as? [String: Any])?[name]
    }

    func testAFileIsTakenOrRefusedByItsNameAsItHovers() throws {
        let (session, win, clip, center) = try boot()
        var sequence = 900, taken = 0
        // Over the issue's zone and one of `.csv` alone, where macOS's `text/csv` for a `.csv` file cannot stand in,
        // `rows.csv` and `ROWS.CSV` hover as copy and arrive, and `notes.txt` and `README` are refused as they hover
        for zone in ["zone", "endings"] {
            for (name, takes) in [("rows.csv", true), ("ROWS.CSV", true), ("notes.txt", false), ("README", false)] {
                sequence += 1
                let info = MockDraggingInfo(board: board([item(try file(name))]), location: try center(zone), window: win, sequence: sequence)
                XCTAssertEqual(clip.draggingEntered(info), takes ? .copy : [], "\(zone): \(name)")
                if takes {
                    XCTAssertTrue(clip.performDragOperation(info), "\(zone): \(name)")
                    taken += 1
                    let delivered = try slot(session, "lastFiles") as? String ?? ""
                    XCTAssertTrue(delivered.hasSuffix("/\(name)"), "\(zone): \(name) delivered \(delivered)")
                }
                FileDrag.ended()
                XCTAssertEqual(try slot(session, "taken") as? Int, taken, "\(zone): \(name)")
            }
        }

        // `rows.csv` beside `notes.txt` over `.csv` alone: one item of two is valid, and the one arrives
        let info = MockDraggingInfo(board: board([item(try file("rows.csv")), item(try file("notes.txt"))]), location: try center("endings"), window: win, sequence: 910)
        info.numberOfValidItemsForDrop = 2
        XCTAssertEqual(clip.draggingEntered(info), .copy)
        XCTAssertEqual(info.numberOfValidItemsForDrop, 1, "the CSV alone counts")
        XCTAssertTrue(clip.performDragOperation(info))
        taken += 1
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)
        XCTAssertEqual((try slot(session, "lastFiles") as? String)?.hasSuffix("/rows.csv"), true)

        // A folder named like a CSV has no name to match an ending
        let csvFolder = folder.appendingPathComponent("data.csv", isDirectory: true)
        try FileManager.default.createDirectory(at: csvFolder, withIntermediateDirectories: true)
        XCTAssertNil(DragAccept.regularFile(of: csvFolder))
        let folderInfo = MockDraggingInfo(board: board([item(csvFolder)]), location: try center("endings"), window: win, sequence: 911)
        XCTAssertEqual(clip.draggingEntered(folderInfo), [])
        FileDrag.ended()
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)

        // A `rows.csv` removed while it hovers has no name at the drop, and nothing arrives
        let gone = try file("rows.csv")
        let goneInfo = MockDraggingInfo(board: board([item(gone)]), location: try center("endings"), window: win, sequence: 912)
        XCTAssertEqual(clip.draggingEntered(goneInfo), .copy)
        try FileManager.default.removeItem(at: gone)
        XCTAssertNil(DragAccept.regularFile(of: gone))
        XCTAssertFalse(clip.performDragOperation(goneInfo))
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)

        // Symlinks are matched by the resolved regular file's name, matching what a newly minted document carries in `e.files`
        let txtTarget = try file("notes.txt")
        let csvLinkToTxt = txtTarget.deletingLastPathComponent().appendingPathComponent("link.csv")
        try FileManager.default.createSymbolicLink(at: csvLinkToTxt, withDestinationURL: txtTarget)
        XCTAssertEqual(DragAccept.regularFile(of: csvLinkToTxt)?.lastPathComponent, "notes.txt")
        let badLinkInfo = MockDraggingInfo(board: board([item(csvLinkToTxt)]), location: try center("endings"), window: win, sequence: 913)
        XCTAssertEqual(clip.draggingEntered(badLinkInfo), [])
        XCTAssertFalse(clip.performDragOperation(badLinkInfo))
        FileDrag.ended()
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)

        // Under a list with an ending, a link's types come from the file it points to as it hovers and at the drop
        let badLinkZoneInfo = MockDraggingInfo(board: board([item(csvLinkToTxt)]), location: try center("zone"), window: win, sequence: 915)
        XCTAssertEqual(clip.draggingEntered(badLinkZoneInfo), [], "text/csv,.csv refuses link.csv -> notes.txt as it hovers")
        XCTAssertFalse(clip.performDragOperation(badLinkZoneInfo), "text/csv,.csv does not mint notes.txt through link.csv")
        FileDrag.ended()
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)
        let mixedLinkInfo = MockDraggingInfo(board: board([item(csvLinkToTxt), item(try file("rows.csv"))]), location: try center("zone"),
                                             window: win, sequence: 916)
        mixedLinkInfo.numberOfValidItemsForDrop = 2
        XCTAssertEqual(clip.draggingEntered(mixedLinkInfo), .copy)
        XCTAssertEqual(mixedLinkInfo.numberOfValidItemsForDrop, 1, "rows.csv alone counts beside link.csv -> notes.txt")
        XCTAssertTrue(clip.performDragOperation(mixedLinkInfo))
        taken += 1
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)
        XCTAssertEqual((try slot(session, "lastFiles") as? String)?.hasSuffix("/rows.csv"), true)
        FileDrag.ended()
        let pdfTarget = try file("report.pdf")
        let plainLinkToPdf = pdfTarget.deletingLastPathComponent().appendingPathComponent("latest")
        try FileManager.default.createSymbolicLink(at: plainLinkToPdf, withDestinationURL: pdfTarget)
        let pdfLinkInfo = MockDraggingInfo(board: board([item(plainLinkToPdf)]), location: try center("pdfs"), window: win, sequence: 917)
        XCTAssertEqual(clip.draggingEntered(pdfLinkInfo), .copy, "application/pdf,.csv takes latest -> report.pdf as it hovers")
        XCTAssertTrue(clip.performDragOperation(pdfLinkInfo))
        taken += 1
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)
        XCTAssertEqual((try slot(session, "lastFiles") as? String)?.hasSuffix("/report.pdf"), true)
        FileDrag.ended()

        let csvTarget = try file("rows.csv")
        let plainLinkToCsv = csvTarget.deletingLastPathComponent().appendingPathComponent("latest")
        try FileManager.default.createSymbolicLink(at: plainLinkToCsv, withDestinationURL: csvTarget)
        XCTAssertEqual(DragAccept.regularFile(of: plainLinkToCsv)?.lastPathComponent, "rows.csv")
        let goodLinkInfo = MockDraggingInfo(board: board([item(plainLinkToCsv)]), location: try center("endings"), window: win, sequence: 914)
        XCTAssertEqual(clip.draggingEntered(goodLinkInfo), .copy)
        XCTAssertTrue(clip.performDragOperation(goodLinkInfo))
        taken += 1
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)
        let deliveredLink = try slot(session, "lastFiles") as? String ?? ""
        XCTAssertTrue(deliveredLink.hasSuffix("/rows.csv"), "delivered \(deliveredLink)")
        FileDrag.ended()
    }

    /// A file type reads what a file URL is on disk, as an ending does: under `text/csv`, a folder named
    /// `data.csv` and a link `link.csv` to `notes.txt` are refused as they hover and at the drop, and a
    /// link `latest` to `rows.csv` arrives as `rows.csv`
    func testAFileTypeIsReadFromTheFileOnDiskNotFromItsName() throws {
        let (session, win, clip, center) = try boot()
        let point = try center("csvType")
        let csvFolder = folder.appendingPathComponent("data.csv", isDirectory: true)
        try FileManager.default.createDirectory(at: csvFolder, withIntermediateDirectories: true)
        let notes = try file("notes.txt")
        let csvLinkToTxt = notes.deletingLastPathComponent().appendingPathComponent("link.csv")
        try FileManager.default.createSymbolicLink(at: csvLinkToTxt, withDestinationURL: notes)
        for (sequence, refused) in [(930, csvFolder), (931, csvLinkToTxt)] {
            let info = MockDraggingInfo(board: board([item(refused)]), location: point, window: win, sequence: sequence)
            XCTAssertEqual(clip.draggingEntered(info), [], "\(refused.lastPathComponent) is refused as it hovers")
            XCTAssertFalse(clip.performDragOperation(info), "\(refused.lastPathComponent) is not minted")
            FileDrag.ended()
        }
        XCTAssertEqual(try slot(session, "taken") as? Int, 0)

        let rows = try file("rows.csv")
        let latest = rows.deletingLastPathComponent().appendingPathComponent("latest")
        try FileManager.default.createSymbolicLink(at: latest, withDestinationURL: rows)
        for (sequence, taken) in [(932, rows), (933, latest)] {
            let info = MockDraggingInfo(board: board([item(taken)]), location: point, window: win, sequence: sequence)
            XCTAssertEqual(clip.draggingEntered(info), .copy, taken.lastPathComponent)
            XCTAssertTrue(clip.performDragOperation(info), taken.lastPathComponent)
            let delivered = try slot(session, "lastFiles") as? String ?? ""
            XCTAssertTrue(delivered.hasSuffix("/rows.csv"), "\(taken.lastPathComponent) delivered \(delivered)")
            FileDrag.ended()
        }
        XCTAssertEqual(try slot(session, "taken") as? Int, 2)
    }

    func testAPromiseHoversAsCopyAndEachArrivingFileIsDecidedByName() throws {
        let (session, win, clip, center) = try boot()
        let point = try center("zone")
        // A promised text file, whose name is unseen until it arrives: `notes.txt` is not minted, `rows.csv` is
        for (sequence, name, takes) in [(920, "notes.txt", false), (921, "rows.csv", true)] {
            let arrived = try file(name)
            let promise = ControlledPromiseReceiver(fileTypes: [UTType.plainText.identifier], fileNames: [name])
            let info = MockDraggingInfo(board: board([item(promise: true)]), location: point, window: win, sequence: sequence, promises: [promise])
            XCTAssertEqual(clip.draggingEntered(info), .copy, name)
            XCTAssertTrue(clip.performDragOperation(info), name)
            XCTAssertEqual(promise.startCount, 1, "the drop asks for the promised file (\(name))")
            promise.deliver(urls: [arrived])
            waitForMainQueue("the promised \(name)'s hop back to the main queue")
            XCTAssertEqual(FileManager.default.fileExists(atPath: arrived.path), takes, "a refused promised file is removed (\(name))")
        }
        XCTAssertEqual(try slot(session, "taken") as? Int, 1)

        // Over `text/csv,.csv`, a promised symlink is decided by the resolved regular file's MIME and name alike,
        // and refusing it removes only the link, never its target
        let txtTarget = try file("notes.txt")
        let csvLinkToTxt = folder.appendingPathComponent("link.csv")
        try FileManager.default.createSymbolicLink(at: csvLinkToTxt, withDestinationURL: txtTarget)
        let badLinkPromise = ControlledPromiseReceiver(fileTypes: [UTType.plainText.identifier], fileNames: ["link.csv"])
        let badLinkInfo = MockDraggingInfo(board: board([item(promise: true)]), location: point, window: win, sequence: 922, promises: [badLinkPromise])
        XCTAssertEqual(clip.draggingEntered(badLinkInfo), .copy, "promised link.csv hovers as copy")
        XCTAssertTrue(clip.performDragOperation(badLinkInfo), "promised link.csv starts")
        badLinkPromise.deliver(urls: [csvLinkToTxt])
        waitForMainQueue("the promised link.csv's hop back to the main queue")
        XCTAssertNil(try? FileManager.default.destinationOfSymbolicLink(atPath: csvLinkToTxt.path), "refused promised link is removed")
        XCTAssertTrue(FileManager.default.fileExists(atPath: txtTarget.path), "refusing link.csv keeps notes.txt on disk")
        XCTAssertEqual(try slot(session, "taken") as? Int, 1, "promised link.csv -> notes.txt is not minted")

        let brokenCsvLink = folder.appendingPathComponent("broken.csv")
        try FileManager.default.createSymbolicLink(at: brokenCsvLink, withDestinationURL: folder.appendingPathComponent("missing.txt"))
        let brokenPromise = ControlledPromiseReceiver(fileTypes: [UTType.plainText.identifier], fileNames: ["broken.csv"])
        let brokenInfo = MockDraggingInfo(board: board([item(promise: true)]), location: point, window: win, sequence: 923, promises: [brokenPromise])
        XCTAssertEqual(clip.draggingEntered(brokenInfo), .copy)
        XCTAssertTrue(clip.performDragOperation(brokenInfo))
        brokenPromise.deliver(urls: [brokenCsvLink])
        waitForMainQueue("the promised broken.csv's hop back to the main queue")
        XCTAssertNil(try? FileManager.default.destinationOfSymbolicLink(atPath: brokenCsvLink.path), "refused broken link is removed")
        XCTAssertEqual(try slot(session, "taken") as? Int, 1, "promised broken.csv is not minted")

        let csvTarget = try file("rows.csv")
        let plainLinkToCsv = folder.appendingPathComponent("latest")
        try FileManager.default.createSymbolicLink(at: plainLinkToCsv, withDestinationURL: csvTarget)
        let goodLinkPromise = ControlledPromiseReceiver(fileTypes: [UTType.plainText.identifier], fileNames: ["latest"])
        let goodLinkInfo = MockDraggingInfo(board: board([item(promise: true)]), location: point, window: win, sequence: 924, promises: [goodLinkPromise])
        XCTAssertEqual(clip.draggingEntered(goodLinkInfo), .copy)
        XCTAssertTrue(clip.performDragOperation(goodLinkInfo))
        goodLinkPromise.deliver(urls: [plainLinkToCsv])
        waitForMainQueue("the promised latest -> rows.csv's hop back to the main queue")
        XCTAssertEqual(try slot(session, "taken") as? Int, 2, "promised latest -> rows.csv is minted")
        XCTAssertEqual((try slot(session, "lastFiles") as? String)?.hasSuffix("/rows.csv"), true, "the resolved rows.csv is minted")
    }

    /// One item that carries both a file promise and a file URL, each read alone above
    func testAnItemsFileURLAndPromiseAreEachTakenByWhatTheyMatch() throws {
        let (session, win, clip, center) = try boot()
        // A PDF promise beside `rows.csv`: the CSV arrives at once over both zones, and the promise never starts
        for (sequence, zone) in [(930, "zone"), (931, "endings")] {
            let pdf = ControlledPromiseReceiver(fileTypes: [UTType.pdf.identifier], fileNames: ["manual.pdf"])
            let info = MockDraggingInfo(board: board([item(try file("rows.csv"), promise: true)]), location: try center(zone),
                                        window: win, sequence: sequence, promises: [pdf])
            XCTAssertEqual(clip.draggingEntered(info), .copy, zone)
            XCTAssertTrue(clip.performDragOperation(info), zone)
            XCTAssertEqual(pdf.startCount, 0, "the PDF promise never starts (\(zone))")
            XCTAssertEqual(try slot(session, "taken") as? Int, sequence - 929, zone)
            XCTAssertEqual((try slot(session, "lastFiles") as? String)?.hasSuffix("/rows.csv"), true, zone)
        }

        // An untyped promise (`fileTypes: []`) beside `rows.csv`: the matching URL wins at once over both
        // `text/csv,.csv` and `.csv`, without starting the provisional promise
        for (sequence, zone) in [(932, "zone"), (933, "endings")] {
            let untyped = ControlledPromiseReceiver(fileTypes: [], fileNames: ["notes.txt"])
            let untypedInfo = MockDraggingInfo(board: board([item(try file("rows.csv"), promise: true)]), location: try center(zone),
                                               window: win, sequence: sequence, promises: [untyped])
            XCTAssertEqual(clip.draggingEntered(untypedInfo), .copy, zone)
            XCTAssertTrue(clip.performDragOperation(untypedInfo), zone)
            XCTAssertEqual(untyped.startCount, 0, "the untyped promise never starts beside a matching URL (\(zone))")
            XCTAssertEqual(try slot(session, "taken") as? Int, sequence - 929, zone)
            XCTAssertEqual((try slot(session, "lastFiles") as? String)?.hasSuffix("/rows.csv"), true, zone)
        }

        // A promised text file beside `preview.png`, which `.csv` does not take: the promise's unseen name hovers as
        // copy, the drop asks for it, and its `rows.csv` arrives
        let promise = ControlledPromiseReceiver(fileTypes: [UTType.plainText.identifier], fileNames: ["rows.csv"])
        let info = MockDraggingInfo(board: board([item(try file("preview.png"), promise: true)]), location: try center("endings"),
                                    window: win, sequence: 934, promises: [promise])
        XCTAssertEqual(clip.draggingEntered(info), .copy)
        XCTAssertTrue(clip.performDragOperation(info))
        XCTAssertEqual(promise.startCount, 1)
        promise.deliver(urls: [try file("rows.csv")])
        waitForMainQueue("the promised rows.csv's hop back to the main queue")
        XCTAssertEqual(try slot(session, "taken") as? Int, 5)
        XCTAssertEqual((try slot(session, "lastFiles") as? String)?.hasSuffix("/rows.csv"), true)
    }

    private func inStaging(_ path: String) -> Bool {
        let root = FileDrag.stagingRoot.resolvingSymlinksInPath().standardizedFileURL.path
        let resolved = URL(fileURLWithPath: path).resolvingSymlinksInPath().standardizedFileURL.path
        return resolved == root || resolved.hasPrefix(root + "/")
    }

    func testAPromisedSymlinkToAnOutsideFileIsCopiedIntoStagingAndMinted() throws {
        let (session, win, clip, center) = try boot()
        let point = try center("zone")

        // A promised symlink inside macOS's staging folder pointing to an outside `rows.csv`:
        // the resolved target is copied into staging under its resolved name, never forwarded directly
        let outsideCsv = try file("rows.csv")
        let promise = ControlledPromiseReceiver(fileTypes: [UTType.plainText.identifier], fileNames: ["latest"])
        let info = MockDraggingInfo(board: board([item(promise: true)]), location: point, window: win, sequence: 940, promises: [promise])
        XCTAssertEqual(clip.draggingEntered(info), .copy)
        XCTAssertTrue(clip.performDragOperation(info))
        let stagingDir = try XCTUnwrap(promise.lastDestinationDir, "receivePromisedFiles passes a staging folder")
        XCTAssertTrue(inStaging(stagingDir.path), "stagingDir sits inside FileDrag.stagingRoot")
        let stagedLink = stagingDir.appendingPathComponent("latest")
        try FileManager.default.createSymbolicLink(at: stagedLink, withDestinationURL: outsideCsv)
        promise.deliver(urls: [stagedLink])
        waitForMainQueue("the staged symlink promise's hop back to the main queue")

        XCTAssertEqual(try slot(session, "taken") as? Int, 1)
        let deliveredDoc = try XCTUnwrap(slot(session, "lastFiles") as? String)
        XCTAssertTrue(deliveredDoc.hasSuffix("/rows.csv"), "delivered \(deliveredDoc)")
        let docFolder = try XCTUnwrap(session.documentCall(["op": "documentFolder", "path": deliveredDoc])["folder"] as? String)
        XCTAssertTrue(inStaging(docFolder), "minted file must live inside stagingRoot, not \(docFolder)")
        XCTAssertNotEqual(
            URL(fileURLWithPath: docFolder).resolvingSymlinksInPath().path,
            outsideCsv.deletingLastPathComponent().resolvingSymlinksInPath().path,
            "the outside target folder must not be minted directly"
        )
        XCTAssertNil(try? FileManager.default.destinationOfSymbolicLink(atPath: stagedLink.path), "the staged symlink is removed")
        XCTAssertTrue(FileManager.default.fileExists(atPath: outsideCsv.path), "the outside original stays on disk")
        let stagedCopy = URL(fileURLWithPath: docFolder).appendingPathComponent("rows.csv")
        XCTAssertEqual(try Data(contentsOf: stagedCopy), try Data(contentsOf: outsideCsv), "staged copy has the target's bytes")

        // For an app declaring CSV documents, the received promised copy must never select `keepDocument` (Open Recent)
        let csvMetadata: [String: Any] = [
            "CFBundleDocumentTypes": [[
                "CFBundleTypeExtensions": ["csv"],
                "LSItemContentTypes": [UTType.commaSeparatedText.identifier],
            ]],
        ]
        let receivePromise = ControlledPromiseReceiver(fileTypes: [UTType.plainText.identifier], fileNames: ["latest"])
        let receiveInfo = MockDraggingInfo(board: board([item(promise: true)]), location: point, window: win, sequence: 941, promises: [receivePromise])
        let rule = try DragAccept.parseDropAcceptLiteral("text/csv,.csv").get()
        var receivedURLs: [URL]?
        FileDrag.receive(receiveInfo, rule: rule, for: session) { urls, _, _, _ in receivedURLs = urls }
        let receiveStagingDir = try XCTUnwrap(receivePromise.lastDestinationDir)
        let receiveLink = receiveStagingDir.appendingPathComponent("latest")
        try FileManager.default.createSymbolicLink(at: receiveLink, withDestinationURL: outsideCsv)
        receivePromise.deliver(urls: [receiveLink])
        waitForMainQueue("FileDrag.receive completion for staged symlink")
        let urls = try XCTUnwrap(receivedURLs)
        XCTAssertEqual(urls.count, 1)
        XCTAssertEqual(urls[0].lastPathComponent, "rows.csv")
        XCTAssertTrue(ExactDocuments.accepts(urls[0], metadata: csvMetadata), "declared CSV metadata accepts rows.csv")
        XCTAssertTrue(FileDrag.isStaged(urls[0]), "staged promised copy satisfies FileDrag.isStaged")
        XCTAssertTrue(
            FileDrag.isStaged(URL(fileURLWithPath: "/private" + urls[0].path)),
            "FileDrag.isStaged normalizes /private/var staging paths"
        )
        XCTAssertFalse(FileDrag.isStaged(outsideCsv), "outside file is not staged")
        var kept: [URL] = [], minted: [URL] = []
        let docs = NodeView.droppedDocuments(
            urls,
            accepts: { ExactDocuments.accepts($0, metadata: csvMetadata) && !FileDrag.isStaged($0) },
            keep: { kept.append($0); return "kept" },
            mint: { minted.append($0); return "minted" }
        )
        XCTAssertTrue(kept.isEmpty, "a promised symlink must never enter keepDocument / Open Recent: \(kept)")
        XCTAssertEqual(minted, urls, "a promised symlink must be minted as a session-scoped copy")
        XCTAssertEqual(docs, ["minted"])

        // Two promised symlinks resolving to two distinct `rows.csv` files both arrive without colliding
        let firstCsv = try file("rows.csv")
        try Data("first\n".utf8).write(to: firstCsv)
        let secondCsv = try file("rows.csv")
        try Data("second\n".utf8).write(to: secondCsv)
        let pairPromise = ControlledPromiseReceiver(fileTypes: [UTType.plainText.identifier], fileNames: ["a", "b"])
        let pairInfo = MockDraggingInfo(board: board([item(promise: true)]), location: point, window: win, sequence: 942, promises: [pairPromise])
        var pairURLs: [URL]?
        FileDrag.receive(pairInfo, rule: rule, for: session) { urls, _, _, _ in pairURLs = urls }
        let pairStaging = try XCTUnwrap(pairPromise.lastDestinationDir)
        let linkA = pairStaging.appendingPathComponent("a")
        let linkB = pairStaging.appendingPathComponent("b")
        try FileManager.default.createSymbolicLink(at: linkA, withDestinationURL: firstCsv)
        try FileManager.default.createSymbolicLink(at: linkB, withDestinationURL: secondCsv)
        pairPromise.deliver(urls: [linkA, linkB])
        waitForMainQueue("FileDrag.receive completion for two staged symlinks")
        let pair = try XCTUnwrap(pairURLs)
        XCTAssertEqual(pair.map(\.lastPathComponent), ["rows.csv", "rows.csv"])
        XCTAssertEqual(try pair.map { try String(decoding: Data(contentsOf: $0), as: UTF8.self) }, ["first\n", "second\n"])

        // Promised symlinks admitted by `files` (`files,.csv` and `files` alone) must also be copied into
        // staging under their resolved name rather than forwarding the link and exposing the outside original
        var expectedTaken = 1
        for (seq, zoneName) in [(943, "filesAndCsv"), (944, "filesOnly")] {
            let zonePoint = try center(zoneName)
            let filesPromise = ControlledPromiseReceiver(fileTypes: [UTType.plainText.identifier], fileNames: ["latest"])
            let filesInfo = MockDraggingInfo(board: board([item(promise: true)]), location: zonePoint, window: win, sequence: seq, promises: [filesPromise])
            XCTAssertEqual(clip.draggingEntered(filesInfo), .copy, zoneName)
            XCTAssertTrue(clip.performDragOperation(filesInfo), zoneName)
            let filesStagingDir = try XCTUnwrap(filesPromise.lastDestinationDir, zoneName)
            let filesStagedLink = filesStagingDir.appendingPathComponent("latest")
            try FileManager.default.createSymbolicLink(at: filesStagedLink, withDestinationURL: outsideCsv)
            filesPromise.deliver(urls: [filesStagedLink])
            waitForMainQueue("staged symlink promise under \(zoneName)")

            expectedTaken += 1
            XCTAssertEqual(try slot(session, "taken") as? Int, expectedTaken, zoneName)
            let filesDoc = try XCTUnwrap(slot(session, "lastFiles") as? String, zoneName)
            XCTAssertTrue(filesDoc.hasSuffix("/rows.csv"), "\(zoneName) delivered \(filesDoc)")
            let filesDocFolder = try XCTUnwrap(session.documentCall(["op": "documentFolder", "path": filesDoc])["folder"] as? String, zoneName)
            XCTAssertTrue(inStaging(filesDocFolder), "\(zoneName): minted file must live inside stagingRoot, not \(filesDocFolder)")
            XCTAssertNotEqual(
                URL(fileURLWithPath: filesDocFolder).resolvingSymlinksInPath().path,
                outsideCsv.deletingLastPathComponent().resolvingSymlinksInPath().path,
                "\(zoneName): outside target folder must not be minted directly"
            )
            XCTAssertNil(try? FileManager.default.destinationOfSymbolicLink(atPath: filesStagedLink.path), "\(zoneName): staged symlink removed")
            // Writing to the staged copy must never alter the outside original
            let filesCopy = URL(fileURLWithPath: filesDocFolder).appendingPathComponent("rows.csv")
            try Data("mutated\n".utf8).write(to: filesCopy)
            XCTAssertEqual(try Data(contentsOf: outsideCsv), Data("id,amount\n1,10\n".utf8), "\(zoneName): outside original unchanged")
        }

        // A dangling promised symlink under `files,.csv` is refused and its link removed
        let brokenFilesPromise = ControlledPromiseReceiver(fileTypes: [UTType.plainText.identifier], fileNames: ["broken"])
        let brokenFilesInfo = MockDraggingInfo(board: board([item(promise: true)]), location: try center("filesAndCsv"), window: win, sequence: 945, promises: [brokenFilesPromise])
        XCTAssertEqual(clip.draggingEntered(brokenFilesInfo), .copy)
        XCTAssertTrue(clip.performDragOperation(brokenFilesInfo))
        let brokenStaging = try XCTUnwrap(brokenFilesPromise.lastDestinationDir)
        let brokenStagedLink = brokenStaging.appendingPathComponent("broken")
        try FileManager.default.createSymbolicLink(at: brokenStagedLink, withDestinationURL: folder.appendingPathComponent("no-such-file.csv"))
        brokenFilesPromise.deliver(urls: [brokenStagedLink])
        waitForMainQueue("dangling symlink promise under files,.csv")
        XCTAssertNil(try? FileManager.default.destinationOfSymbolicLink(atPath: brokenStagedLink.path), "dangling promised link removed")
        XCTAssertEqual(try slot(session, "taken") as? Int, expectedTaken, "dangling promised link delivers nothing")

        // Destroying the session deletes its staged copy while keeping the outside original intact
        session.destroy()
        sessions.removeAll { $0 === session }
        XCTAssertFalse(FileManager.default.fileExists(atPath: stagedCopy.path), "destroying the session removes the staged copy")
        XCTAssertTrue(FileManager.default.fileExists(atPath: outsideCsv.path), "destroying the session keeps the outside original")
    }

    func testAddingAnEndingPreservesADocumentPackageMimeMatch() throws {
        let (session, win, clip, center) = try boot()
        var taken = 0

        // Create a real macOS document package (`book.ibooks`) typed `application/x-ibooks-folder`
        let packagePlace = folder.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: packagePlace, withIntermediateDirectories: true)
        let bookPackage = packagePlace.appendingPathComponent("book.ibooks", isDirectory: true)
        try FileManager.default.createDirectory(at: bookPackage, withIntermediateDirectories: true)
        try Data("chapter".utf8).write(to: bookPackage.appendingPathComponent("chapter.txt"))
        let pkgValues = try bookPackage.resourceValues(forKeys: [.isPackageKey, .isRegularFileKey, .contentTypeKey])
        XCTAssertEqual(pkgValues.isPackage, true, "book.ibooks is a macOS document package")
        XCTAssertEqual(pkgValues.isRegularFile, false, "book.ibooks is not a regular file")
        XCTAssertEqual(pkgValues.contentType?.preferredMIMEType, "application/x-ibooks-folder")
        XCTAssertNil(DragAccept.regularFile(of: bookPackage), "a package is not a regular file")

        // Matches `application/x-ibooks-folder` alone and still matches when `,.csv` is added
        for (sequence, zone) in [(950, "pkgMime"), (951, "pkgAndCsv")] {
            let info = MockDraggingInfo(board: board([item(bookPackage)]), location: try center(zone), window: win, sequence: sequence)
            XCTAssertEqual(clip.draggingEntered(info), .copy, "\(zone) hovers book.ibooks as copy")
            XCTAssertTrue(clip.performDragOperation(info), "\(zone) accepts book.ibooks at drop")
            taken += 1
            XCTAssertEqual(try slot(session, "taken") as? Int, taken, zone)
            XCTAssertEqual((try slot(session, "lastFiles") as? String)?.hasSuffix("/book.ibooks"), true, zone)
            FileDrag.ended()
        }

        // Mixed drag (`book.ibooks` beside `notes.txt`) over `application/x-ibooks-folder,.csv` counts and delivers only the package
        let mixedInfo = MockDraggingInfo(board: board([item(bookPackage), item(try file("notes.txt"))]), location: try center("pkgAndCsv"), window: win, sequence: 952)
        mixedInfo.numberOfValidItemsForDrop = 2
        XCTAssertEqual(clip.draggingEntered(mixedInfo), .copy)
        XCTAssertEqual(mixedInfo.numberOfValidItemsForDrop, 1, "book.ibooks alone counts beside notes.txt")
        XCTAssertTrue(clip.performDragOperation(mixedInfo))
        taken += 1
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)
        XCTAssertEqual((try slot(session, "lastFiles") as? String)?.hasSuffix("/book.ibooks"), true)
        FileDrag.ended()

        // Regular CSV still matches `application/x-ibooks-folder,.csv`
        let csvInfo = MockDraggingInfo(board: board([item(try file("rows.csv"))]), location: try center("pkgAndCsv"), window: win, sequence: 953)
        XCTAssertEqual(clip.draggingEntered(csvInfo), .copy)
        XCTAssertTrue(clip.performDragOperation(csvInfo))
        taken += 1
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)
        XCTAssertEqual((try slot(session, "lastFiles") as? String)?.hasSuffix("/rows.csv"), true)
        FileDrag.ended()

        // A document package has no name for ending matching, so `.ibooks` alone refuses it
        let endingOnlyInfo = MockDraggingInfo(board: board([item(bookPackage)]), location: try center("pkgEnding"), window: win, sequence: 954)
        XCTAssertEqual(clip.draggingEntered(endingOnlyInfo), [], ".ibooks refuses a package as it hovers")
        XCTAssertFalse(clip.performDragOperation(endingOnlyInfo), ".ibooks refuses a package at drop")
        FileDrag.ended()
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)

        // Symlinks to a package or a regular file are decided by their target's kind and content type
        let csvLinkToBook = folder.appendingPathComponent("link.csv")
        try FileManager.default.createSymbolicLink(at: csvLinkToBook, withDestinationURL: bookPackage)
        for (sequence, zone) in [(955, "zone"), (956, "endings")] {
            let linkRefused = MockDraggingInfo(board: board([item(csvLinkToBook)]), location: try center(zone), window: win, sequence: sequence)
            XCTAssertEqual(clip.draggingEntered(linkRefused), [], "\(zone) refuses link.csv -> book.ibooks")
            XCTAssertFalse(clip.performDragOperation(linkRefused), "\(zone) does not drop link.csv -> book.ibooks")
            FileDrag.ended()
        }
        let linkToBookAccepted = MockDraggingInfo(board: board([item(csvLinkToBook)]), location: try center("pkgAndCsv"), window: win, sequence: 957)
        XCTAssertEqual(clip.draggingEntered(linkToBookAccepted), .copy, "pkgAndCsv accepts link.csv -> book.ibooks")
        XCTAssertTrue(clip.performDragOperation(linkToBookAccepted))
        taken += 1
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)
        XCTAssertEqual((try slot(session, "lastFiles") as? String)?.hasSuffix("/book.ibooks"), true)
        FileDrag.ended()

        let ibooksLinkToTxt = folder.appendingPathComponent("fake.ibooks")
        try FileManager.default.createSymbolicLink(at: ibooksLinkToTxt, withDestinationURL: try file("notes.txt"))
        let badPkgLink = MockDraggingInfo(board: board([item(ibooksLinkToTxt)]), location: try center("pkgAndCsv"), window: win, sequence: 958)
        XCTAssertEqual(clip.draggingEntered(badPkgLink), [], "pkgAndCsv refuses fake.ibooks -> notes.txt")
        XCTAssertFalse(clip.performDragOperation(badPkgLink))
        FileDrag.ended()
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)

        // A plain folder named `data.csv` (not a package) stays refused under `text/csv,.csv`
        let plainCsvFolder = folder.appendingPathComponent("plain-folder-check", isDirectory: true).appendingPathComponent("data.csv", isDirectory: true)
        try FileManager.default.createDirectory(at: plainCsvFolder, withIntermediateDirectories: true)
        let plainFolderInfo = MockDraggingInfo(board: board([item(plainCsvFolder)]), location: try center("zone"), window: win, sequence: 959)
        XCTAssertEqual(clip.draggingEntered(plainFolderInfo), [], "text/csv,.csv refuses a plain folder named data.csv")
        XCTAssertFalse(clip.performDragOperation(plainFolderInfo))
        FileDrag.ended()
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)

        // A promised symlink to a package is copied into staging under its resolved name
        let pkgPromise = ControlledPromiseReceiver(fileTypes: [UTType.plainText.identifier], fileNames: ["book-link"])
        let pkgPromiseInfo = MockDraggingInfo(board: board([item(promise: true)]), location: try center("pkgAndCsv"), window: win, sequence: 960, promises: [pkgPromise])
        XCTAssertEqual(clip.draggingEntered(pkgPromiseInfo), .copy)
        XCTAssertTrue(clip.performDragOperation(pkgPromiseInfo))
        let pkgStaging = try XCTUnwrap(pkgPromise.lastDestinationDir)
        let stagedPkgLink = pkgStaging.appendingPathComponent("book-link")
        try FileManager.default.createSymbolicLink(at: stagedPkgLink, withDestinationURL: bookPackage)
        pkgPromise.deliver(urls: [stagedPkgLink])
        waitForMainQueue("the staged package symlink promise's hop back to the main queue")
        taken += 1
        XCTAssertEqual(try slot(session, "taken") as? Int, taken)
        let deliveredPkgDoc = try XCTUnwrap(slot(session, "lastFiles") as? String)
        XCTAssertTrue(deliveredPkgDoc.hasSuffix("/book.ibooks"), "delivered \(deliveredPkgDoc)")
        let pkgDocFolder = try XCTUnwrap(session.documentCall(["op": "documentFolder", "path": deliveredPkgDoc])["folder"] as? String)
        XCTAssertTrue(inStaging(pkgDocFolder), "promised package copy lives inside stagingRoot, not \(pkgDocFolder)")
        XCTAssertNil(try? FileManager.default.destinationOfSymbolicLink(atPath: stagedPkgLink.path), "the staged package symlink is removed")
        XCTAssertTrue(FileManager.default.fileExists(atPath: bookPackage.appendingPathComponent("chapter.txt").path), "original package stays intact")
    }
}
#endif
