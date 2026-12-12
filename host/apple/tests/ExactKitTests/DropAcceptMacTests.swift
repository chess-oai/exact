// @ref LLP 1094.002 D1–D6 — AppKit's side of drop acceptance and custom drag data: the
// pasteboard types destinations register as nodes mount, the app's own drag found by its
// sequence number, `OwnDrag` settled once for every drop, the other nodes' leaves sent as a
// drop is taken, promised files filtered one by one, `numberOfValidItemsForDrop` set to a
// subset and back, the 256-item window for custom data, `SpringLoadMac` over a `DropClipView`,
// a `RunnerTableView` and the native editors in it, and a window header that the toolbar
// leaves authored when any visible node in it hears a drag.
#if os(macOS)
import AppKit
import UniformTypeIdentifiers
import XCTest
@testable import ExactCollections
@testable import ExactDragOut
@testable import ExactImages
@testable import ExactKit
@testable import ExactNavigation

final class DropAcceptMacTests: XCTestCase {
    private var windows: [NSWindow] = []
    private var sessions: [ExactSession] = []
    private var boards: [NSPasteboard] = []
    private var folder: URL!

    override func setUpWithError() throws {
        _ = NSApplication.shared
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("mac-drop-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDown() {
        FileDrag.ended()
        SpringLoadMac.reset()
        OwnDrag.clearActiveTableForTesting()
        for session in sessions { session.destroy() }
        sessions = []
        for window in windows { window.close() }
        windows = []
        for board in boards { board.releaseGlobally() }
        boards = []
        try? FileManager.default.removeItem(at: folder)
        super.tearDown()
    }

    private func fixtureFile(_ name: String, _ bytes: String = "data") throws -> URL {
        let url = folder.appendingPathComponent(name)
        try Data(bytes.utf8).write(to: url)
        return url
    }

    private func makeBoard(_ items: [NSPasteboardItem]) -> NSPasteboard {
        let board = NSPasteboard(name: .init("exact-accept-mac-\(UUID().uuidString)"))
        boards.append(board)
        board.clearContents()
        board.writeObjects(items)
        return board
    }

    private func makeWindow(size: CGSize = CGSize(width: 480, height: 400)) -> NSWindow {
        let win = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        windows.append(win)
        return win
    }

    private func compile(_ source: String) throws -> Data {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        try source.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        let errors = Pipe()
        compiler.standardError = errors
        try compiler.run()
        let said = String(decoding: errors.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0, said)
        return try Data(contentsOf: dir.appendingPathComponent("app.plan"))
    }

    private func boot(_ source: String, size: CGSize = CGSize(width: 480, height: 400)) throws -> (ExactSession, NSWindow) {
        let session = ExactApp.shared.makeSession(label: "drop-mac-\(UUID().uuidString)")
        sessions.append(session)
        let win = makeWindow(size: size)
        let mount = NSView(frame: NSRect(origin: .zero, size: size))
        win.contentView = mount
        let view = ExactView(session: session)
        view.frame = mount.bounds
        mount.addSubview(view)
        XCTAssertNil(session.boot(plan: try compile(source), size: size).error)
        win.layoutIfNeeded()
        return (session, win)
    }

    private func stateSlot(_ session: ExactSession, _ name: String) throws -> Any? {
        let state = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(session.agent(#"{"op":"state"}"#).utf8)) as? [String: Any])
        return (state["slots"] as? [String: Any])?[name]
    }

    private func node(_ presenter: Presenter, testId: String) throws -> NodeView {
        try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == testId }, "missing \(testId)")
    }

    private func center(_ view: NSView) -> NSPoint {
        view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
    }

    private func customItem(_ type: String, _ data: String) -> NSPasteboardItem {
        let item = NSPasteboardItem()
        if let apple = DragAccept.appleCustomType(type) {
            item.setData(Data(data.utf8), forType: .init(apple))
        }
        return item
    }

    private func slot<T: Equatable>(_ session: ExactSession, _ name: String, is value: T) -> Bool {
        (try? stateSlot(session, name) as? T) == value
    }

    // MARK: 1. Lifting custom data alone, item counts, and the types destinations register

    func testOutboundCustomOnlyLiftAndItemCountsAndDynamicRegistration() throws {
        let p = Presenter()
        let win = makeWindow()
        win.contentView = p.viewport
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 10, "kind": "view", "props": ["draggable": "true", "dataTransferType": "x-exact/landmark", "dataTransferData": ""]],
            ["op": "create", "id": 11, "kind": "view", "props": [
                "draggable": "true", "dataTransferType": "x-exact/landmark", "dataTransferData": "1016",
                "dataTransferText": "Fuji", "dataTransferUrl": "https://example.com/1016",
                "dataTransferFiles": "assets/a.jpg", "dataTransferFileNames": "a.jpg",
            ]],
            ["op": "create", "id": 12, "kind": "view", "props": [
                "draggable": "true", "dataTransferType": "x-exact/album", "dataTransferData": "col-1",
                "dataTransferFiles": "assets/a.jpg\nassets/b.jpg", "dataTransferFileNames": "a.jpg\nb.jpg",
            ]],
            ["op": "create", "id": 13, "kind": "button", "handlers": ["press"], "props": ["springload": "true"]],
            ["op": "children", "id": 1, "ids": [10, 11, 12, 13]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 480.0, "h": 400.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 50.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 12, "x": 0.0, "y": 100.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 13, "x": 0.0, "y": 150.0, "w": 100.0, "h": 40.0],
        ]))

        // Empty custom data (`data=""`) alone lifts, with `dev.exact.type.landmark` on its item
        let emptyCustom = DragItemsMac.items(of: try XCTUnwrap(p.views[10]), in: nil)
        XCTAssertEqual(emptyCustom.count, 1)
        let pb0 = try XCTUnwrap(emptyCustom[0].item as? NSPasteboardItem)
        XCTAssertEqual(pb0.data(forType: .init("dev.exact.type.landmark")), Data())

        // A card with a photo, text, a link and custom data lifts one item, the custom data on it
        let cardItems = DragItemsMac.items(of: try XCTUnwrap(p.views[11]), in: nil)
        XCTAssertEqual(cardItems.count, 1)
        let cardPb = makeBoard([])
        if let writer = cardItems[0].item as? NSPasteboardWriting { cardPb.writeObjects([writer]) }
        let cardItem0 = try XCTUnwrap(cardPb.pasteboardItems?.first)
        XCTAssertEqual(cardItem0.data(forType: .init("dev.exact.type.landmark")), Data("1016".utf8))

        // A node of several files lifts an item per file, the custom type on the first only
        let multiItems = DragItemsMac.items(of: try XCTUnwrap(p.views[12]), in: nil)
        XCTAssertEqual(multiItems.count, 2)
        let multiPb = makeBoard([])
        multiPb.writeObjects(multiItems.compactMap { $0.item as? NSPasteboardWriting })
        XCTAssertEqual(multiPb.pasteboardItems?.count, 2)
        XCTAssertEqual(multiPb.pasteboardItems?[0].data(forType: .init("dev.exact.type.album")), Data("col-1".utf8))
        XCTAssertNil(multiPb.pasteboardItems?[1].data(forType: .init("dev.exact.type.album")))

        // A route with only spring loading registers the base types and its nodes' `dev.exact.type.*` on the viewport's `DropClipView`
        let clip = try XCTUnwrap(p.viewport.contentView as? DropClipView)
        XCTAssertTrue(clip.registeredTypes.contains(.init("dev.exact.type.landmark")))
        XCTAssertTrue(clip.registeredTypes.contains(.init("dev.exact.type.album")))
    }

    func testPlanDragTypesCommandRegistersLiteralTypesOnSpringOnlyRoute() throws {
        let source = """
        component App
          state route = "list"
          action goDrop
            route = "drop"
          action dropped(e: DragEvent)
            route = e.items.length > 0 ? "done" : "drop"
          view
            column width="100%" height="100%"
              if route == "list"
                button testId="folder" press=goDrop springload=true width=120 height=44
                  text "Folder"
              else
                box testId="zone" width=200 height=120 drop=dropped dropAccept="x-exact/landmark"
                  text "Drop"

        """
        let (session, _) = try boot(source)
        let clip = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
        XCTAssertTrue(clip.registeredTypes.contains(.init("dev.exact.type.landmark")), "a route with only spring loading registers the plan's literal custom types")
    }

    // MARK: 2. The app's own drag by its sequence number, across two windows and an unmount

    func testOwnDragSequenceProvenanceAcrossTwoWindowsAndUnmount() throws {
        let makePresenter: () -> (Presenter, NSWindow) = {
            let p = Presenter()
            let win = self.makeWindow()
            win.contentView = p.viewport
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["drop"],
                 "props": ["draggable": "true", "dataTransferType": "x-exact/landmark", "dataTransferData": "1016", "dropAccept": "x-exact/landmark", "dropReject": "1016\n"]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 200.0],
            ]))
            return (p, win)
        }
        let (pA, winA) = makePresenter()
        let (pB, winB) = makePresenter()
        let nodeA = try XCTUnwrap(pA.views[1]), nodeB = try XCTUnwrap(pB.views[1])
        XCTAssertEqual(nodeA.id, nodeB.id, "the two windows' nodes have the same id")

        let lifted = try XCTUnwrap(OwnDrag.LiftedItem.capture(nodeA))
        let own = OwnDrag(items: [lifted]) {}
        OwnDrag.register(sequence: 77, drag: own)
        defer { OwnDrag.retire(sequence: 77) }

        let board = makeBoard([customItem("x-exact/landmark", "1016")])
        let infoA = MockDraggingInfo(board: board, location: center(nodeA), window: winA, sequence: 77)
        let infoB = MockDraggingInfo(board: board, location: center(nodeB), window: winB, sequence: 77)

        // The drag is refused over its own source in window A, and its provenance holds A's node, not B's
        XCTAssertTrue(own.containsSource(presenterId: ObjectIdentifier(pA), nodeId: nodeA.id, incarnation: nodeA.incarnation))
        XCTAssertFalse(own.containsSource(presenterId: ObjectIdentifier(pB), nodeId: nodeB.id, incarnation: nodeB.incarnation))
        XCTAssertNil(FileDrag.moved(try XCTUnwrap(pA.viewport.contentView as? DropClipView), infoA))
        XCTAssertNil(FileDrag.moved(try XCTUnwrap(pB.viewport.contentView as? DropClipView), infoB), "B's dropReject refuses 1016 in the app's own drag")

        // With A's node unmounted during the drag, its snapshot still serves window B
        pA.apply(wireBatch([["op": "roots", "ids": []], ["op": "destroy", "id": 1]]))
        XCTAssertTrue(own.containsSource(presenterId: ObjectIdentifier(pA), nodeId: lifted.nodeId, incarnation: lifted.incarnation))
        XCTAssertNil(FileDrag.moved(try XCTUnwrap(pB.viewport.contentView as? DropClipView), infoB), "dropReject still refuses after the source unmounts")

        // Once its sequence is retired, a drag with that number is another app's, which `dropAccept` matches during the hover
        OwnDrag.retire(sequence: 77)
        FileDrag.ended()
        let external = MockDraggingInfo(board: board, location: center(nodeB), window: winB, sequence: 77)
        XCTAssertEqual(FileDrag.moved(try XCTUnwrap(pB.viewport.contentView as? DropClipView), external), .copy, "a drag of a retired sequence hovers as another app's")
    }

    // MARK: 3. Each pairing of a matching or refusing parent and child, flipped under a drag held still with no `dragover`

    func testNestedFourCombinationsAndStationaryFlipWithoutDragover() throws {
        let p = Presenter()
        let win = makeWindow()
        win.contentView = p.viewport
        var events: [String] = []
        p.onClipboard = { id, kind, _ in events.append("\(id):\(kind)") }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["drop", "dragenter", "dragleave"], "props": ["dropAccept": "x-exact/landmark"]],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["drop", "dragenter", "dragleave"], "props": ["dropAccept": "x-exact/landmark"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 20.0, "y": 20.0, "w": 120.0, "h": 120.0],
        ]))
        let clip = try XCTUnwrap(p.viewport.contentView as? DropClipView)
        let child = try XCTUnwrap(p.views[2])
        let board = makeBoard([customItem("x-exact/landmark", "1016")])
        let info = MockDraggingInfo(board: board, location: center(child), window: win, sequence: 10)

        // 1. Both match: the child takes the drag, and the parent, which declares `dropAccept`, does not enter
        XCTAssertEqual(FileDrag.moved(clip, info), .copy)
        XCTAssertEqual(events, ["2:55"])

        // 2. The child flips to refusing under the still drag, with no `dragover` handler anywhere
        events = []
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["dropAccept": "x-exact/other"]]]))
        XCTAssertTrue(FileDrag.frameForTesting(), "the flip under the still drag asks for a frame's look with no dragover handler")
        XCTAssertEqual(events, ["2:56"], "the child leaves, and the parent does not enter")
        XCTAssertNil(FileDrag.moved(clip, info), "a matching parent over a refusing child refuses")

        // 3. The parent refuses and the child matches again: the child enters
        events = []
        p.apply(wireBatch([
            ["op": "props", "id": 1, "set": ["dropAccept": "x-exact/other"]],
            ["op": "props", "id": 2, "set": ["dropAccept": "x-exact/landmark"]],
        ]))
        XCTAssertTrue(FileDrag.frameForTesting())
        XCTAssertEqual(events, ["2:55"])
        XCTAssertEqual(FileDrag.moved(clip, info), .copy)

        // 4. Both refuse: the child leaves, and neither enters
        events = []
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["dropAccept": "x-exact/other"]]]))
        XCTAssertTrue(FileDrag.frameForTesting())
        XCTAssertEqual(events, ["2:56"])
        XCTAssertNil(FileDrag.moved(clip, info))
    }

    // MARK: 4. Release order and the taker's liveness

    func testSynchronousDropDeliversBeforeClosingItsHoverChain() throws {
        let source = """
        component App
          state log = ""
          state disabled = false
          action enter(zone: string)
            log = `${log}${zone}.enter;`
          action leave(zone: string, e: DragEvent)
            disabled = true
            log = `${log}${zone}.leave:${e.types.join(",")}:${e.dropEffect}:${e.items.length}:${e.files.length}:${e.text}:${e.url}:${e.clientY > 0 && e.offsetY > 0};`
          action took(zone: string, e: DragEvent)
            log = `${log}${zone}.drop:${e.items.map(i => i.data).join(",")};`
          view
            column width="100%" height="100%" dragenter=enter("outer") dragleave=leave("outer") drop=took("outer")
              column width=240 height=160 dragenter=enter("middle") dragleave=leave("middle") drop=took("middle")
                button testId="child" width=200 height=120 disabled=disabled dragenter=enter("child") dragleave=leave("child") drop=took("child") dropAccept="x-exact/landmark"
                  text "Drop"
        """
        let (session, win) = try boot(source)
        let clip = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
        let child = try node(session.presenter, testId: "child")
        let board = makeBoard([customItem("x-exact/landmark", "42")])
        let info = MockDraggingInfo(board: board, location: center(child), window: win, sequence: 20)
        XCTAssertEqual(clip.draggingEntered(info), .copy)
        XCTAssertTrue(clip.performDragOperation(info))
        clip.draggingEnded(info)
        XCTAssertEqual(
            try stateSlot(session, "log") as? String,
            "child.enter;middle.enter;outer.enter;child.drop:42;middle.leave:x-exact/landmark:none:0:0:::true;outer.leave:x-exact/landmark:none:0:0:::true;"
        )
    }

    func testAsyncPromiseDropNonOwnerDisablesAndRemovesTaker() throws {
        let jpg = try fixtureFile("photo.jpg", "jpeg")
        let pdf = try fixtureFile("doc.pdf", "pdf")

        // (i) The parent's `dragleave` disables the taker, a form `button` or a `row`: the parent's leave, then the
        // taker's, and no drop
        for (idx, tag) in ["button", "row"].enumerated() {
            let source = """
            component App
              state log = ""
              state off = false
              action parentLeave
                log = `${log}parent.dragleave;`
                off = true
              action takerLeave
                log = `${log}taker.dragleave;`
              action takerDrop(e: DragEvent)
                log = `${log}taker.drop:${e.files.length};`
              view
                column testId="parent" width="100%" height="100%" dragleave=parentLeave
                  \(tag) testId="taker" width=200 height=120 disabled=off dragleave=takerLeave drop=takerDrop dropAccept="image/jpeg"
                    text "Target"

            """
            let (session, win) = try boot(source)
            let clip = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
            let taker = try node(session.presenter, testId: "taker")
            let promise = ControlledPromiseReceiver(fileTypes: [UTType.jpeg.identifier], fileNames: ["photo.jpg"])
            let pb = NSPasteboardItem()
            if let firstType = NSFilePromiseReceiver.readableDraggedTypes.first { pb.setData(Data(), forType: .init(firstType)) }
            let info = MockDraggingInfo(board: makeBoard([pb]), location: center(taker), window: win, sequence: 300 + idx, promises: [promise])
            XCTAssertEqual(clip.draggingEntered(info), .copy)
            XCTAssertTrue(clip.performDragOperation(info))
            XCTAssertEqual(try stateSlot(session, "log") as? String, "parent.dragleave;", "the parent leaves on the turn the drop is taken (\(tag))")
            promise.deliver(urls: [jpg])
            waitFor("the \(tag) taker leaves on settlement") { slot(session, "log", is: "parent.dragleave;taker.dragleave;") }
            waitForMainQueue("a promised file's hop back to the main queue")
            XCTAssertEqual(try stateSlot(session, "log") as? String, "parent.dragleave;taker.dragleave;", "the disabled \(tag) taker leaves as the drop settles, with no drop and no second parent leave")
        }

        // (ii) The parent's `dragleave` removes the taker from `presenter.views`, its renewals unchanged: only the parent leaves
        do {
            let p = Presenter()
            let session = ExactApp.shared.makeSession(label: "mac-remove-taker")
            sessions.append(session)
            p.session = session
            let win = makeWindow()
            win.contentView = p.viewport
            var heard: [String] = []
            p.onClipboard = { id, kind, _ in
                heard.append("\(id):\(kind)")
                if id == 1 && kind == 56 {
                    // Remove the taker from `presenter.views`, its renewals as they are
                    p.views.removeValue(forKey: 2)
                }
            }
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["dragenter", "dragleave"]],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["drop", "dragenter", "dragleave"], "props": ["dropAccept": "image/jpeg"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                ["op": "frame", "id": 2, "x": 20.0, "y": 20.0, "w": 120.0, "h": 120.0],
            ]))
            let clip = try XCTUnwrap(p.viewport.contentView as? DropClipView)
            let taker = try XCTUnwrap(p.views[2])
            let renewalsBefore = taker.renewals
            let promise = ControlledPromiseReceiver(fileTypes: [UTType.jpeg.identifier], fileNames: ["photo.jpg"])
            let pb = NSPasteboardItem()
            if let firstType = NSFilePromiseReceiver.readableDraggedTypes.first { pb.setData(Data(), forType: .init(firstType)) }
            let info = MockDraggingInfo(board: makeBoard([pb]), location: center(taker), window: win, sequence: 31, promises: [promise])
            XCTAssertEqual(clip.draggingEntered(info), .copy)
            heard = []
            XCTAssertTrue(clip.performDragOperation(info))
            XCTAssertEqual(taker.renewals, renewalsBefore, "renewals unchanged")
            XCTAssertEqual(promise.startCount, 1, "the drop started reading its promised file")
            promise.deliver(urls: [jpg])
            waitForMainQueue("a promised file's hop back to the main queue")
            XCTAssertEqual(heard, ["1:56"], "only the parent's dragleave: the removed taker hears no drop and no leave")
        }

        // (iii) A promise of several files filtered file by file, whichever arrives first, with `fileNames` empty
        // until `receivePromisedFiles` starts and `OwnDrag` settled once
        for (idx, deliveryOrder) in [[jpg, pdf], [pdf, jpg]].enumerated() {
            let source = """
            component App
              state count = 0
              action dropped(e: DragEvent)
                count = e.files.length
              view
                column testId="zone" width="100%" height="100%" drop=dropped dropAccept="image/jpeg"
                  text "Images"

            """
            let (session, win) = try boot(source)
            let clip = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
            let zone = try node(session.presenter, testId: "zone")
            let seq = 32 + idx
            let own = OwnDrag {}
            OwnDrag.register(sequence: seq, drag: own)
            defer { OwnDrag.retire(sequence: seq) }
            let promise = ControlledPromiseReceiver(fileTypes: [UTType.jpeg.identifier, UTType.pdf.identifier], fileNames: ["photo.jpg", "doc.pdf"])
            XCTAssertTrue(promise.fileNames.isEmpty, "fileNames starts empty before receivePromisedFiles")
            let pb = NSPasteboardItem()
            if let firstType = NSFilePromiseReceiver.readableDraggedTypes.first { pb.setData(Data(), forType: .init(firstType)) }
            let info = MockDraggingInfo(board: makeBoard([pb]), location: center(zone), window: win, sequence: seq, promises: [promise])
            XCTAssertEqual(clip.draggingEntered(info), .copy)
            XCTAssertTrue(clip.performDragOperation(info))
            var endedOk: Bool?
            own.ended(taken: true) { endedOk = $0 }
            XCTAssertNil(endedOk, "OwnDrag waits for both promised files (order=\(idx))")
            promise.deliver(urls: [deliveryOrder[0]])
            waitForMainQueue("a promised file's hop back to the main queue")
            XCTAssertNil(endedOk, "the first file does not settle a promise of two (order=\(idx))")
            promise.deliver(urls: [deliveryOrder[1]])
            waitFor("the drag settles once both files arrive (order=\(idx))") { endedOk != nil }
            XCTAssertEqual(try stateSlot(session, "count") as? Int, 1, "only photo.jpg is delivered (order=\(idx))")
            XCTAssertEqual(endedOk, true, "OwnDrag settles as delivered once the JPEG arrives (order=\(idx))")
        }
    }

    // MARK: 5. `OwnDrag` settled once: a native field, a refusing field, promises that arrive late or fail, and `dragend` last

    func testBalancedOwnDragSettlement() throws {
        let jpg = try fixtureFile("a.jpg", "jpeg")

        // (a) A native field's insertion settles `OwnDrag` as delivered; a refusing field settles it as not, without `super`
        do {
            let source = """
            component App
              state val = "init"
              state refused = ""
              action typed(v: string)
                val = v
              action fieldDrop(e: DragEvent)
                refused = "dropped"
              view
                column width="100%" height="100%"
                  textarea testId="plain" value=val input=typed width=200 height=60
                  textarea testId="owned" value="keep" drop=fieldDrop dropAccept="x-exact/landmark" width=200 height=60

            """
            let (session, win) = try boot(source)
            let plain = try XCTUnwrap(try node(session.presenter, testId: "plain").textArea)
            let owned = try XCTUnwrap(try node(session.presenter, testId: "owned").textArea)

            let own1 = OwnDrag {}
            OwnDrag.register(sequence: 40, drag: own1)
            let pbText1 = NSPasteboardItem()
            pbText1.setString("Hello", forType: .string)
            let info1 = MockDraggingInfo(board: makeBoard([pbText1]), location: center(plain), window: win, sequence: 40)
            _ = plain.draggingEntered(info1)
            let inserted = plain.performDragOperation(info1)
            var ended1: Bool?
            own1.ended(taken: true) { ended1 = $0 }
            XCTAssertEqual(ended1, inserted, "the native field settles OwnDrag by what super.performDragOperation returned")
            OwnDrag.retire(sequence: 40)

            let own2 = OwnDrag {}
            OwnDrag.register(sequence: 41, drag: own2)
            let pbText2 = NSPasteboardItem()
            pbText2.setString("Hello", forType: .string)
            let info2 = MockDraggingInfo(board: makeBoard([pbText2]), location: center(owned), window: win, sequence: 41)
            XCTAssertEqual(owned.draggingEntered(info2), [], "a field whose node declares drop refuses without super")
            XCTAssertFalse(owned.performDragOperation(info2))
            XCTAssertEqual(owned.string, "keep", "refused field did not insert text")
            var ended2: Bool?
            own2.ended(taken: true) { ended2 = $0 }
            XCTAssertEqual(ended2, false, "the refusing field settles OwnDrag as not delivered")
            OwnDrag.retire(sequence: 41)
        }

        // (b) A promise that arrives late, one that fails, and a target removed while it loads all keep `dragend` last
        for outcome in ["succeed", "fail", "remove"] {
            let source = """
            component App
              state dropped = 0
              action onDrop(e: DragEvent)
                dropped = e.files.length
              view
                column testId="zone" width="100%" height="100%" drop=onDrop dropAccept="image/jpeg"
                  text "Zone"

            """
            let (session, win) = try boot(source)
            let clip = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
            let zone = try node(session.presenter, testId: "zone")
            var order: [String] = []
            let seq = outcome == "succeed" ? 42 : (outcome == "fail" ? 43 : 44)
            let own = OwnDrag { order.append("start") }
            OwnDrag.register(sequence: seq, drag: own)
            let promise = ControlledPromiseReceiver(fileTypes: [UTType.jpeg.identifier], fileNames: ["a.jpg"])
            let pb = NSPasteboardItem()
            if let firstType = NSFilePromiseReceiver.readableDraggedTypes.first { pb.setData(Data(), forType: .init(firstType)) }
            let info = MockDraggingInfo(board: makeBoard([pb]), location: center(zone), window: win, sequence: seq, promises: [promise])
            XCTAssertEqual(clip.draggingEntered(info), .copy)
            XCTAssertTrue(clip.performDragOperation(info))
            own.ended(taken: true) { ok in order.append("end:\(ok)") }
            XCTAssertEqual(order, ["start"], "dragend waits while the promise loads (\(outcome))")
            if outcome == "remove" {
                session.presenter.views.removeValue(forKey: zone.id)
                promise.deliver(urls: [jpg])
            } else if outcome == "succeed" {
                promise.deliver(urls: [jpg])
            } else {
                promise.fail()
            }
            waitFor("the drag settles (\(outcome))") { order.count == 2 }
            let expectOk = outcome == "succeed"
            XCTAssertEqual(order, ["start", "end:\(expectOk)"], outcome)
            XCTAssertEqual(try stateSlot(session, "dropped") as? Int, expectOk ? 1 : 0, outcome)
            OwnDrag.retire(sequence: seq)
        }
    }

    // MARK: 6. `numberOfValidItemsForDrop` set to a subset and back, and the custom window's edge

    func testValidItemSubsetAnd2To4RestorationAnd257ItemBoundary() throws {
        let jpg1 = try fixtureFile("1.jpg", "j1"), jpg2 = try fixtureFile("2.jpg", "j2")
        let pdf1 = try fixtureFile("1.pdf", "p1"), pdf2 = try fixtureFile("2.pdf", "p2")

        let p = Presenter()
        let win = makeWindow()
        win.contentView = p.viewport
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["drop"], "props": ["dropAccept": "image/jpeg"]],
            ["op": "create", "id": 3, "kind": "view", "handlers": ["drop"], "props": ["dropAccept": "files"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 100.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 120.0, "w": 400.0, "h": 100.0],
        ]))
        let clip = try XCTUnwrap(p.viewport.contentView as? DropClipView)
        let jpegRow = try XCTUnwrap(p.views[2]), allRow = try XCTUnwrap(p.views[3])

        let pbItems: [NSPasteboardItem] = [jpg1, pdf1, jpg2, pdf2].map { url in
            let item = NSPasteboardItem()
            item.setString(url.absoluteString, forType: .fileURL)
            return item
        }
        let info = MockDraggingInfo(board: makeBoard(pbItems), location: center(jpegRow), window: win, sequence: 50)
        info.numberOfValidItemsForDrop = 4
        XCTAssertEqual(clip.draggingEntered(info), .copy)
        XCTAssertEqual(info.numberOfValidItemsForDrop, 2, "two of the four files match image/jpeg")
        XCTAssertEqual(info.lastImageComponentCounts, [1, 0, 1, 0], "the items that do not match lose their drag images")

        // Move, within the same `DropClipView`, from the row two files match to the row all four match
        info.location = center(allRow)
        XCTAssertEqual(clip.draggingUpdated(info), .copy)
        XCTAssertEqual(info.numberOfValidItemsForDrop, 4, "the full count comes back within the same DropClipView")
        XCTAssertEqual(info.lastImageComponentCounts, [1, 1, 1, 1], "every drag image comes back")
        FileDrag.ended()

        // The custom window's edge (i): items 0 to 255 match nothing, and item 256 carries a JPEG and `x-exact/landmark`
        let source = """
        component App
          state filesCount = 0
          state itemsCount = 0
          action onCustom(e: DragEvent)
            itemsCount = e.items.length
          action onMixed(e: DragEvent)
            filesCount = e.files.length
            itemsCount = e.items.length
          view
            column width="100%" height="100%"
              box testId="customOnly" width=400 height=100 drop=onCustom dropAccept="x-exact/landmark"
              box testId="mixed" width=400 height=100 drop=onMixed dropAccept="files,x-exact/landmark"

        """
        let (session, win2) = try boot(source)
        let clip2 = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
        let customOnly = try node(session.presenter, testId: "customOnly")
        let mixed = try node(session.presenter, testId: "mixed")

        var items257: [NSPasteboardItem] = (0..<256).map { _ in
            let pb = NSPasteboardItem()
            pb.setData(Data("x".utf8), forType: .init("com.example.unrelated"))
            return pb
        }
        let item256 = NSPasteboardItem()
        item256.setString(jpg1.absoluteString, forType: .fileURL)
        item256.setData(Data("over-limit".utf8), forType: .init("dev.exact.type.landmark"))
        items257.append(item256)

        let info257 = MockDraggingInfo(board: makeBoard(items257), location: center(customOnly), window: win2, sequence: 51)
        info257.numberOfValidItemsForDrop = 257
        XCTAssertEqual(clip2.draggingEntered(info257), [], "custom data alone at index 256 is refused")
        XCTAssertEqual(info257.numberOfValidItemsForDrop, 257, "a refusal leaves numberOfValidItemsForDrop as it is")

        info257.location = center(mixed)
        XCTAssertEqual(clip2.draggingUpdated(info257), .copy, "a target of files and custom data accepts the JPEG at index 256")
        XCTAssertTrue(clip2.performDragOperation(info257))
        XCTAssertEqual(try stateSlot(session, "filesCount") as? Int, 1, "the JPEG at index 256 arrives")
        XCTAssertEqual(try stateSlot(session, "itemsCount") as? Int, 0, "the custom data at index 256 is skipped")

        // The custom window's edge (ii), for AppKit's subset: items 0 to 254 match nothing, 255 carries `x-exact/landmark`,
        // and 256 `x-exact/landmark` and `x-exact/other`
        var subsetItems: [NSPasteboardItem] = (0..<255).map { _ in
            let pb = NSPasteboardItem()
            pb.setData(Data("x".utf8), forType: .init("com.example.unrelated"))
            return pb
        }
        subsetItems.append(customItem("x-exact/landmark", "at-255"))
        let at256 = customItem("x-exact/landmark", "at-256")
        at256.setData(Data("other".utf8), forType: .init("dev.exact.type.other"))
        subsetItems.append(at256)

        let subsetInfo = MockDraggingInfo(board: makeBoard(subsetItems), location: center(customOnly), window: win2, sequence: 52)
        subsetInfo.numberOfValidItemsForDrop = 257
        let offer257 = FileDrag.inspectOffer(subsetInfo)
        XCTAssertEqual(offer257.types, ["x-exact/landmark"], "e.types omits x-exact/other at index 256")
        XCTAssertEqual(clip2.draggingEntered(subsetInfo), .copy)
        XCTAssertEqual(subsetInfo.numberOfValidItemsForDrop, 1, "index 255 counts, and index 256 does not")
        FileDrag.ended()

        // The custom window's edge (iii): without a written `dropAccept`, every file and the text after them arrive
        let omittedSource = """
        component App
          state fCount = 0
          state gotText = ""
          action onDrop(e: DragEvent)
            fCount = e.files.length
            gotText = e.text
          view
            column testId="all" width="100%" height="100%" drop=onDrop
              text "All"

        """
        let (omittedSession, win3) = try boot(omittedSource)
        let clip3 = try XCTUnwrap(omittedSession.presenter.viewport.contentView as? DropClipView)
        var legacyItems: [NSPasteboardItem] = (0..<256).map { _ in
            let pb = NSPasteboardItem()
            pb.setString(jpg1.absoluteString, forType: .fileURL)
            return pb
        }
        let pb257 = NSPasteboardItem()
        pb257.setString("trailing-text", forType: .string)
        legacyItems.append(pb257)
        let infoLegacy = MockDraggingInfo(board: makeBoard(legacyItems), location: center(try node(omittedSession.presenter, testId: "all")), window: win3, sequence: 53)
        XCTAssertEqual(clip3.draggingEntered(infoLegacy), .copy)
        XCTAssertTrue(clip3.performDragOperation(infoLegacy))
        XCTAssertEqual(try stateSlot(omittedSession, "fCount") as? Int, 256)
        XCTAssertEqual(try stateSlot(omittedSession, "gotText") as? String, "trailing-text")
    }

    // MARK: 7. `SpringLoadMac` over a `DropClipView`, a `RunnerTableView`, and the controls and native editors in its rows

    func testSpringLoadMacOverRunnerTableViewRowsControlsGapsAndNestedEditor() throws {
        // Part A: button rows that declare `springload` and `drop` in a `RunnerTableView`, highlighted on their `TableRowCell` and pressed through `TableFeed.pressRow`
        let rowSource = """
        component App
          state opened = -1
          state droppedCount = 0
          action openRow(r: number)
            opened = r
          action onRowDrop(e: DragEvent)
            droppedCount = droppedCount + e.items.length
          view
            column width="100%" height="100%"
              list virtualized=true estimated-item-height=56 flex=1 width="100%" testId="rows"
                for r in [0, 1] key=`k${r}`
                  button press=openRow(r) springload=true drop=onRowDrop dropAccept="x-exact/landmark" testId=`row-${r}` height=56 width="100%"
                    text `Row ${r}`

        """
        let rowFixture = try TableFixture(count: 2, size: CGSize(width: 480, height: 320), table: true, source: rowSource)
        defer { rowFixture.close() }
        let clip = try XCTUnwrap(rowFixture.clip as? DropClipView)
        XCTAssertTrue(rowFixture.table.registeredDraggedTypes.isEmpty, "the DropClipView receives alone, and the RunnerTableView registers nothing")
        XCTAssertFalse(clip.registeredTypes.isEmpty)

        let row0Rect = rowFixture.table.convert(rowFixture.table.rect(ofRow: 0), to: nil)
        let row1Rect = rowFixture.table.convert(rowFixture.table.rect(ofRow: 1), to: nil)
        let row0Point = NSPoint(x: row0Rect.minX + 16, y: row0Rect.midY)
        let row1Point = NSPoint(x: row1Rect.minX + 16, y: row1Rect.midY)
        let gapPoint = NSPoint(x: row0Rect.midX, y: 20)

        let landmarkInfo = MockDraggingInfo(board: makeBoard([customItem("x-exact/landmark", "1016")]), location: row0Point, window: rowFixture.window, sequence: 60)
        XCTAssertEqual(clip.springLoadingEntered(landmarkInfo), .enabled)
        let cell0 = try XCTUnwrap(rowFixture.table.rowView(atRow: 0, makeIfNecessary: false)?.view(atColumn: 0) as? TableRowCell)
        landmarkInfo.mockSpringHighlight = .emphasized
        clip.springLoadingHighlightChanged(landmarkInfo)
        XCTAssertEqual(cell0.springLoadingHighlight, NSSpringLoadingHighlight.emphasized)

        landmarkInfo.location = row1Point
        XCTAssertEqual(clip.springLoadingUpdated(landmarkInfo), .enabled)
        XCTAssertEqual(landmarkInfo.resetSpringLoadingCount, 1, "switching rows calls resetSpringLoading")
        XCTAssertEqual(cell0.springLoadingHighlight, NSSpringLoadingHighlight.none)
        clip.springLoadingActivated(true, draggingInfo: landmarkInfo)
        rowFixture.settle()
        XCTAssertEqual(try stateSlot(rowFixture.session, "opened") as? Int, 1, "springLoadingActivated presses row 1 through TableFeed.pressRow")

        let refusedInfo = MockDraggingInfo(board: makeBoard([customItem("x-exact/other", "99")]), location: row0Point, window: rowFixture.window, sequence: 61)
        XCTAssertEqual(clip.springLoadingEntered(refusedInfo), [], "a row that also declares drop does not spring for a drag it refuses")

        let gapInfo = MockDraggingInfo(board: makeBoard([customItem("x-exact/landmark", "1016")]), location: gapPoint, window: rowFixture.window, sequence: 63)
        XCTAssertEqual(clip.springLoadingEntered(gapInfo), [])

        // Part B: a control that declares `springload` and a native editor, both in a `RunnerTableView` row
        let nestedSource = """
        component App
          state nestedClicks = 0
          state droppedCount = 0
          state draft = "start"
          action nestedPress
            nestedClicks = nestedClicks + 1
          action onRowDrop(e: DragEvent)
            droppedCount = droppedCount + e.items.length
          action onInput(v: string)
            draft = v
          view
            column width="100%" height="100%"
              list virtualized=true estimated-item-height=56 flex=1 width="100%" testId="rows"
                for r in [0] key=`k${r}`
                  row drop=onRowDrop dropAccept="x-exact/landmark" testId="row-0" height=56 gap=8 align-items="center" width="100%"
                    button press=nestedPress springload=true testId="btn-0" width=80 height=32
                      text "Action"
                    textarea value=draft input=onInput testId="field-0" width=120 height=32

        """
        let nestedFixture = try TableFixture(count: 1, size: CGSize(width: 480, height: 220), table: true, source: nestedSource)
        defer { nestedFixture.close() }
        let nestedClip = try XCTUnwrap(nestedFixture.clip as? DropClipView)

        let btn0 = try nestedFixture.node("btn-0")
        let btnInfo = MockDraggingInfo(board: makeBoard([customItem("x-exact/other", "99")]), location: center(btn0), window: nestedFixture.window, sequence: 62)
        XCTAssertEqual(nestedClip.springLoadingEntered(btnInfo), .enabled)
        nestedClip.springLoadingActivated(true, draggingInfo: btnInfo)
        nestedFixture.settle()
        XCTAssertEqual(try stateSlot(nestedFixture.session, "nestedClicks") as? Int, 1)

        let field0 = try XCTUnwrap(try nestedFixture.node("field-0").textArea as? TextArea)
        let textPb = NSPasteboardItem()
        textPb.setString(" typed", forType: .string)
        let textOverField = MockDraggingInfo(board: makeBoard([textPb]), location: center(field0), window: nestedFixture.window, sequence: 64)
        XCTAssertTrue(FileDrag.fieldKeepsNative(field0, textOverField), "the row's editor inserts plain text itself")
        XCTAssertEqual(field0.springLoadingEntered(textOverField), [], "nothing springs while the field edits natively")
        XCTAssertNotEqual(field0.draggingEntered(textOverField), [], "the row's native editor accepts the plain text")
        XCTAssertTrue(field0.prepareForDragOperation(textOverField))
        XCTAssertTrue(field0.performDragOperation(textOverField), "the plain text goes into the row's editor")
        XCTAssertTrue(field0.string.contains("typed"), "the row's editor holds the dropped text: \(field0.string)")

        let beforeCustom = field0.string
        let customOverField = MockDraggingInfo(board: makeBoard([customItem("x-exact/landmark", "555")]), location: center(field0), window: nestedFixture.window, sequence: 65)
        XCTAssertFalse(FileDrag.fieldKeepsNative(field0, customOverField), "an ancestor's written dropAccept claims the custom drag over the row's editor")
        XCTAssertEqual(field0.draggingEntered(customOverField), .copy)
        XCTAssertTrue(field0.performDragOperation(customOverField))
        nestedFixture.settle()
        XCTAssertEqual(try stateSlot(nestedFixture.session, "droppedCount") as? Int, 1, "the row takes the custom drop over its native editor")
        XCTAssertEqual(field0.string, beforeCustom, "the custom drop leaves the row editor's text as it was")
    }

    // MARK: 8. `HeaderMac` keeps a header authored for a drag handler or `springload` on any visible node

    func testHeaderMacExhaustiveSubtreeWalkDeclinesProjectionForRootReadoutButtonAndSegmentTab() throws {
        func buildHeader(extra: [[String: Any]] = [], headerHandlers: [String] = [], headerProps: [String: String] = [:],
                         buttonHandlers: [String] = ["press"], buttonProps: [String: String] = ["accessibilityLabel": "Add"],
                         readoutHandlers: [String] = [], tabHandlers: [String] = ["press"], tabProps: [String: String] = [:],
                         includeSegments: Bool = false) -> Presenter {
            let p = Presenter()
            let win = makeWindow(size: CGSize(width: 700, height: 400))
            win.contentView = p.viewport
            var ops: [[String: Any]] = [
                ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "a"]],
                ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "a"]],
                ["op": "create", "id": 10, "kind": "view", "props": ["semanticTag": "header"].merging(headerProps) { $1 }, "handlers": headerHandlers],
                ["op": "create", "id": 11, "kind": "text", "props": ["text": "Library", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1"]],
                ["op": "create", "id": 12, "kind": "text", "props": ["text": "Synced", "accessibilityRole": "status"], "handlers": readoutHandlers],
                ["op": "create", "id": 13, "kind": "button", "props": buttonProps, "handlers": buttonHandlers],
                ["op": "create", "id": 130, "kind": "image", "props": ["symbolName": "plus"]],
                ["op": "create", "id": 15, "kind": "view"],
                ["op": "children", "id": 13, "ids": [130]],
            ]
            var headerKids = [11, 12, 13]
            var segments: [[String: Any]] = []
            if includeSegments {
                ops += [
                    ["op": "create", "id": 20, "kind": "view", "props": ["accessibilityRole": "tablist", "accessibilityLabel": "Filter"]],
                    ["op": "create", "id": 21, "kind": "button", "props": ["accessibilityRole": "tab", "accessibilitySelected": "true"].merging(tabProps) { $1 }, "handlers": tabHandlers],
                    ["op": "create", "id": 210, "kind": "text", "props": ["text": "All"]],
                    ["op": "create", "id": 22, "kind": "button", "props": ["accessibilityRole": "tab", "accessibilitySelected": "false"], "handlers": ["press"]],
                    ["op": "create", "id": 220, "kind": "text", "props": ["text": "Favs"]],
                    ["op": "children", "id": 21, "ids": [210]],
                    ["op": "children", "id": 22, "ids": [220]],
                    ["op": "children", "id": 20, "ids": [21, 22]],
                ]
                headerKids.append(20)
                segments = [segmented(20, [21, 22])]
            }
            ops += extra
            ops += [
                ["op": "children", "id": 10, "ids": headerKids],
                ["op": "children", "id": 2, "ids": [10, 15]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
            ]
            for id in [1, 2, 10, 11, 12, 13, 130, 15] + (includeSegments ? [20, 21, 210, 22, 220] : []) {
                ops.append(["op": "frame", "id": id, "x": 0.0, "y": 0.0, "w": 60.0, "h": 30.0])
            }
            p.apply(segments.isEmpty ? wireBatch(ops) : wireBatch(ops, segments: segments))
            _ = p.toolbar.attach(to: win)
            return p
        }

        // The header without them projects
        let baseline = buildHeader(includeSegments: true)
        XCTAssertTrue(baseline.toolbar.projected, "baseline header with segments projects")

        // 1. The `<header>` itself declares `drop`
        let rootDrop = buildHeader(headerHandlers: ["drop"])
        XCTAssertFalse(rootDrop.toolbar.projected, "a header that declares drop stays authored")
        XCTAssertFalse(try XCTUnwrap(rootDrop.views[10]).isHidden)

        // 2. A status readout declares `drop`
        let readoutDrop = buildHeader(readoutHandlers: ["drop"])
        XCTAssertFalse(readoutDrop.toolbar.projected, "a status readout that declares drop keeps the header authored")

        // 3. A button declares `springload="true"`
        let buttonSpring = buildHeader(buttonProps: ["accessibilityLabel": "Add", "springload": "true"])
        XCTAssertFalse(buttonSpring.toolbar.projected, "a button that declares springload keeps the header authored")

        // 4. A `tab` in `rule.segments` declares `springload="true"` or `drop`, though its `<tablist>` has no handlers
        let tabSpring = buildHeader(tabProps: ["springload": "true"], includeSegments: true)
        XCTAssertFalse(tabSpring.toolbar.projected, "a tab that declares springload keeps the header authored, though its tablist has no handlers")

        let tabDrop = buildHeader(tabHandlers: ["press", "drop"], includeSegments: true)
        XCTAssertFalse(tabDrop.toolbar.projected, "a tab that declares drop keeps the header authored, though its tablist has no handlers")

        // 5. A button with `visibility: hidden` leaves the header projected; a `visibility: visible` child in a hidden wrapper keeps it authored
        let hidden: [String: Any] = ["visibility": "hidden"]
        let hiddenBtn = buildHeader(extra: [["op": "style", "id": 13, "style": hidden], ["op": "style", "id": 130, "style": hidden]],
                                    buttonProps: ["accessibilityLabel": "Add", "springload": "true"])
        XCTAssertTrue(hiddenBtn.toolbar.projected, "a hidden header button leaves the header projected")
        let visibleChild = buildHeader(extra: [
            ["op": "style", "id": 13, "style": hidden], ["op": "style", "id": 130, "style": hidden],
            ["op": "create", "id": 131, "kind": "view", "handlers": ["drop"], "props": [:], "style": ["visibility": "visible"]],
            ["op": "children", "id": 13, "ids": [130, 131]],
            ["op": "frame", "id": 131, "x": 0.0, "y": 0.0, "w": 20.0, "h": 20.0],
        ])
        XCTAssertFalse(visibleChild.toolbar.projected, "a visible drop child in a visibility:hidden wrapper keeps the header authored")
    }

    // MARK: 9. Choosing an item's file, a release across siblings, refusing editors, spring checks, segments, the sidebar and reset

    func testPromiseSelectionUnknownMimeSiblingCrossingAndOwnDropEditors() throws {
        let jpg = try fixtureFile("pic.jpg", "jpeg")
        let pdf = try fixtureFile("manual.pdf", "pdf")

        // (a) A promise of a public type with no known MIME type is accepted on hover, for now, and filtered at release
        do {
            let source = """
            component App
              state count = 0
              action dropped(e: DragEvent)
                count = e.files.length
              view
                column testId="zone" width="100%" height="100%" drop=dropped dropAccept="image/jpeg"
                  text "Images"
            """
            let (session, win) = try boot(source)
            let clip = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
            let zone = try node(session.presenter, testId: "zone")
            let unknown = ControlledPromiseReceiver(fileTypes: [], fileNames: ["pic.jpg"])
            let pb = NSPasteboardItem()
            if let firstType = NSFilePromiseReceiver.readableDraggedTypes.first { pb.setData(Data(), forType: .init(firstType)) }
            let info = MockDraggingInfo(board: makeBoard([pb]), location: center(zone), window: win, sequence: 70, promises: [unknown])
            XCTAssertEqual(clip.draggingEntered(info), .copy, "the promise with no known MIME type is accepted on hover, for now")
            XCTAssertTrue(clip.performDragOperation(info))
            XCTAssertEqual(unknown.startCount, 1)
            unknown.deliver(urls: [jpg])
            waitFor("the promised JPEG arrives") { slot(session, "count", is: 1) }
        }

        // (b) A PDF promise and a JPEG file URL, on one item or on two, deliver the JPEG at once and never start the
        // PDF promise that does not match
        for sameItem in [true, false] {
            let source = """
            component App
              state count = 0
              action dropped(e: DragEvent)
                count = e.files.length
              view
                column testId="zone" width="100%" height="100%" drop=dropped dropAccept="image/jpeg"
                  text "Images"
            """
            let (session, win) = try boot(source)
            let clip = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
            let zone = try node(session.presenter, testId: "zone")
            let pdfPromise = ControlledPromiseReceiver(fileTypes: [UTType.pdf.identifier], fileNames: ["manual.pdf"])
            var items: [NSPasteboardItem] = []
            if sameItem {
                let pb = NSPasteboardItem()
                if let firstType = NSFilePromiseReceiver.readableDraggedTypes.first { pb.setData(Data(), forType: .init(firstType)) }
                pb.setString(jpg.absoluteString, forType: .fileURL)
                items = [pb]
            } else {
                let pb0 = NSPasteboardItem()
                pb0.setString(jpg.absoluteString, forType: .fileURL)
                let pb1 = NSPasteboardItem()
                if let firstType = NSFilePromiseReceiver.readableDraggedTypes.first { pb1.setData(Data(), forType: .init(firstType)) }
                items = [pb0, pb1]
            }
            let info = MockDraggingInfo(board: makeBoard(items), location: center(zone), window: win, sequence: sameItem ? 71 : 72, promises: [pdfPromise])
            XCTAssertEqual(clip.draggingEntered(info), .copy)
            XCTAssertTrue(clip.performDragOperation(info))
            XCTAssertEqual(pdfPromise.startCount, 0, "the PDF promise that does not match never starts (sameItem=\(sameItem))")
            XCTAssertEqual(try stateSlot(session, "count") as? Int, 1, "the JPEG arrives at once (sameItem=\(sameItem))")
            _ = pdf
        }

        // (c) A release that crosses from sibling A to B: A's `dragleave` disables B, but B's drop runs first
        do {
            let source = """
            component App
              state log = ""
              state offB = false
              action leaveA
                log = `${log}A.dragleave;`
                offB = true
              action dropB(e: DragEvent)
                log = `${log}B.drop:${e.items.map(i => i.data).join(",")};`
              view
                row width="100%" height="100%"
                  box testId="sibA" width=200 height=200 dragleave=leaveA
                    text "A"
                  button testId="sibB" width=200 height=200 disabled=offB drop=dropB dropAccept="x-exact/landmark"
                    text "B"
            """
            let (session, win) = try boot(source)
            let clip = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
            let sibA = try node(session.presenter, testId: "sibA")
            let sibB = try node(session.presenter, testId: "sibB")
            let info = MockDraggingInfo(board: makeBoard([customItem("x-exact/landmark", "77")]), location: center(sibA), window: win, sequence: 73)
            _ = clip.draggingEntered(info)
            // Release over B with no `draggingUpdated` between
            info.location = center(sibB)
            XCTAssertTrue(clip.performDragOperation(info))
            XCTAssertEqual(try stateSlot(session, "log") as? String, "B.drop:77;A.dragleave;", "B's drop runs before A's dragleave")
        }

        // (d) A `TextArea` and a `Field` whose nodes declare `drop` refuse a drag of RTF alone, and a drag over its own source, without `super`
        do {
            let source = """
            component App
              state drops = 0
              action onDrop(e: DragEvent)
                drops = drops + 1
              view
                column width="100%" height="100%"
                  textarea testId="ta" value="keep-ta" drop=onDrop dropAccept="x-exact/landmark" width=200 height=60
                  input testId="inp" value="keep-inp" drop=onDrop dropAccept="x-exact/landmark" width=200 height=32
            """
            let (session, win) = try boot(source)
            let taNode = try node(session.presenter, testId: "ta")
            let inpNode = try node(session.presenter, testId: "inp")
            let ta = try XCTUnwrap(taNode.textArea)
            let inp = try XCTUnwrap(inpNode.field as? Field)

            // A drag of RTF alone, no base type, is refused (`[]`, false) without `super`
            let rtfPb = NSPasteboardItem()
            rtfPb.setData(Data("{\\rtf1 hello}".utf8), forType: .rtf)
            let rtfInfoTa = MockDraggingInfo(board: makeBoard([rtfPb]), location: center(ta), window: win, sequence: 74)
            XCTAssertEqual(ta.draggingEntered(rtfInfoTa), [])
            XCTAssertFalse(ta.prepareForDragOperation(rtfInfoTa))
            XCTAssertFalse(ta.performDragOperation(rtfInfoTa))
            XCTAssertEqual(ta.string, "keep-ta")

            let rtfPb2 = NSPasteboardItem()
            rtfPb2.setData(Data("{\\rtf1 hello}".utf8), forType: .rtf)
            let rtfInfoInp = MockDraggingInfo(board: makeBoard([rtfPb2]), location: center(inp), window: win, sequence: 75)
            XCTAssertEqual(inp.draggingEntered(rtfInfoInp), [])
            XCTAssertFalse(inp.prepareForDragOperation(rtfInfoInp))
            XCTAssertFalse(inp.performDragOperation(rtfInfoInp))
            XCTAssertEqual(inp.stringValue, "keep-inp")

            // A drag over its own source (a cancel) is refused the same way, without `super`
            let selfOwn = OwnDrag(items: [OwnDrag.LiftedItem(
                presenterId: ObjectIdentifier(session.presenter), nodeId: taNode.id, incarnation: taNode.incarnation,
                customType: nil, customData: nil
            )]) {}
            OwnDrag.register(sequence: 76, drag: selfOwn)
            defer { OwnDrag.retire(sequence: 76) }
            let txtPb = NSPasteboardItem()
            txtPb.setString("self-text", forType: .string)
            let selfInfo = MockDraggingInfo(board: makeBoard([txtPb]), location: center(ta), window: win, sequence: 76)
            XCTAssertEqual(ta.draggingEntered(selfInfo), [])
            XCTAssertFalse(ta.prepareForDragOperation(selfInfo))
            XCTAssertFalse(ta.performDragOperation(selfInfo))
            XCTAssertEqual(ta.string, "keep-ta")
        }

        // (e) Item 0 has an unreadable promise and a JPEG file URL, item 1 a JPEG promise: item 1's promise does not
        // take item 0's place, and both files count and arrive
        do {
            let jpg2 = try fixtureFile("pic2.jpg", "jpeg2")
            let source = """
            component App
              state count = 0
              action dropped(e: DragEvent)
                count = e.files.length
              view
                column testId="zone" width="100%" height="100%" drop=dropped dropAccept="image/jpeg"
                  text "Images"
            """
            let (session, win) = try boot(source)
            let clip = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
            let zone = try node(session.presenter, testId: "zone")
            let pb0 = NSPasteboardItem()
            if let firstType = NSFilePromiseReceiver.readableDraggedTypes.first { pb0.setData(Data(), forType: .init(firstType)) }
            pb0.setString(jpg.absoluteString, forType: .fileURL)
            let pb1 = NSPasteboardItem()
            if let firstType = NSFilePromiseReceiver.readableDraggedTypes.first { pb1.setData(Data(), forType: .init(firstType)) }
            let promise1 = ControlledPromiseReceiver(fileTypes: [UTType.jpeg.identifier], fileNames: ["pic2.jpg"])
            // Only item 1 makes a readable `NSFilePromiseReceiver`; item 0's promise is unreadable
            let info = MockDraggingInfo(board: makeBoard([pb0, pb1]), location: center(zone), window: win, sequence: 78, promisesByIndex: [1: promise1])
            info.numberOfValidItemsForDrop = 2
            XCTAssertEqual(clip.draggingEntered(info), .copy)
            XCTAssertEqual(info.numberOfValidItemsForDrop, 2, "item 0's JPEG URL and item 1's JPEG promise both count")
            XCTAssertTrue(clip.performDragOperation(info))
            XCTAssertEqual(promise1.startCount, 1)
            promise1.deliver(urls: [jpg2])
            waitFor("item 0's URL and item 1's promise both arrive") { slot(session, "count", is: 2) }
        }

        // (e2) An item that advertises an unreadable promise and carries plain text, with no receiver and no file URL, reads
        // as words at hover and at release alike, under a written `text/plain` and under no `dropAccept`
        for acceptAttr in [" dropAccept=\"text/plain\"", ""] {
            let source = """
            component App
              state got = ""
              action dropped(e: DragEvent)
                got = e.text
              view
                column testId="zone" width="100%" height="100%" drop=dropped\(acceptAttr)
                  text "Words"
            """
            let (session, win) = try boot(source)
            let clip = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
            let zone = try node(session.presenter, testId: "zone")
            let pb = NSPasteboardItem()
            if let firstType = NSFilePromiseReceiver.readableDraggedTypes.first { pb.setData(Data(), forType: .init(firstType)) }
            pb.setString("hello-words", forType: .string)
            let info = MockDraggingInfo(board: makeBoard([pb]), location: center(zone), window: win, sequence: acceptAttr.isEmpty ? 83 : 82, promisesByIndex: [:])
            XCTAssertEqual(clip.draggingEntered(info), .copy, "the hover accepts the item's words (\(acceptAttr))")
            XCTAssertTrue(clip.performDragOperation(info))
            XCTAssertEqual(try stateSlot(session, "got") as? String, "hello-words", "the release delivers the text the hover accepted (\(acceptAttr))")
        }

        // (f) An ancestor's refusal over a plain editor, from a source that allows no copy, keeps `super` out of the hover,
        // the prepare and the release; and a bound `dropAccept="none,files"` logs its refusal once for each change.
        do {
            let source = """
            component App
              state bad = false
              action flip
                bad = true
              action onDrop(e: DragEvent)
                bad = bad
              view
                column testId="anc" width="100%" height="100%" drop=onDrop dropAccept=(bad ? "none,files" : "x-exact/landmark")
                  textarea testId="plainTa" value="stay" width=200 height=60
                  button testId="flipBtn" press=flip width=80 height=30
                    text "Flip"
            """
            let (session, win) = try boot(source)
            let ta = try XCTUnwrap(try node(session.presenter, testId: "plainTa").textArea)
            let mixed = customItem("x-exact/landmark", "42")
            mixed.setString("injected", forType: .string)
            // The source allows a move only: the ancestor claims `x-exact/landmark` and forbids it, and `super` is not called
            let moveOnly = MockDraggingInfo(board: makeBoard([mixed]), location: center(ta), window: win, operations: .move, sequence: 79)
            XCTAssertEqual(ta.draggingEntered(moveOnly), [], "the ancestor's refusal keeps the editor from inserting on hover")
            XCTAssertFalse(ta.prepareForDragOperation(moveOnly), "the ancestor's refusal returns false in prepare, without super")
            XCTAssertFalse(ta.performDragOperation(moveOnly), "the ancestor's refusal returns false in perform, without super")
            XCTAssertEqual(ta.string, "stay")

            // Bind `dropAccept` to the invalid "none,files": its refusal is logged once
            let flipBtn = try node(session.presenter, testId: "flipBtn")
            session.apply(session.runtime.press(flipBtn.id, now: session.now()))
            let journal1 = session.agent(#"{"op":"logs","since":0}"#)
            XCTAssertTrue(journal1.contains("dropAccept: refused"), "the bound dropAccept's refusal is logged: \(journal1)")
            let count1 = journal1.components(separatedBy: "dropAccept: refused").count - 1
            session.presenter.syncDragDestinations()
            let count2 = session.agent(#"{"op":"logs","since":0}"#).components(separatedBy: "dropAccept: refused").count - 1
            XCTAssertEqual(count2, count1, "an unchanged bound dropAccept logs its refusal no more")
        }
    }

    func testSpringLoadRecheckContentSegmentsSidebarSpringAndResetUnregister() throws {
        // (a) `SpringLoadMac` finds the target again at activation: a pointer that moved off it presses nothing
        do {
            let source = """
            component App
              state clicks = 0
              action hit
                clicks = clicks + 1
              view
                column width="100%" height="100%"
                  button testId="btn" press=hit springload=true width=120 height=44
                    text "Go"
                  box testId="empty" width=120 height=44
            """
            let (session, win) = try boot(source)
            let clip = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
            let btn = try node(session.presenter, testId: "btn")
            let empty = try node(session.presenter, testId: "empty")
            let info = MockDraggingInfo(board: makeBoard([customItem("x-exact/landmark", "1")]), location: center(btn), window: win, sequence: 80)
            XCTAssertEqual(clip.springLoadingEntered(info), .enabled)
            // The pointer moved off the button before activation, so nothing is pressed
            info.location = center(empty)
            clip.springLoadingActivated(true, draggingInfo: info)
            XCTAssertEqual(try stateSlot(session, "clicks") as? Int, 0, "a pointer that moved off springs nothing")

            // `Presenter.reset()` unregisters the `DropClipView` even when no listening node comes after
            XCTAssertFalse(clip.registeredTypes.isEmpty)
            session.presenter.reset()
            XCTAssertTrue(clip.registeredTypes.isEmpty, "reset unregisters the viewport's DropClipView")
        }

        // (b) The page's `SegmentsMac` leaves a tablist that declares `springload` or `drop` authored, not an `NSSegmentedControl`
        do {
            for prop in [("springload", "true", ["press"]), ("", "", ["press", "drop"])] {
                let p = Presenter()
                let win = makeWindow()
                win.contentView = p.viewport
                var tabProps = ["accessibilityRole": "tab"]
                if !prop.0.isEmpty { tabProps[prop.0] = prop.1 }
                p.apply(wireBatch([
                    ["op": "create", "id": 10, "kind": "view", "props": ["accessibilityRole": "tablist"]],
                    ["op": "create", "id": 11, "kind": "button", "props": tabProps, "handlers": prop.2],
                    ["op": "create", "id": 12, "kind": "button", "props": ["accessibilityRole": "tab"], "handlers": ["press"]],
                    ["op": "create", "id": 13, "kind": "text", "props": ["text": "One"]],
                    ["op": "create", "id": 14, "kind": "text", "props": ["text": "Two"]],
                    ["op": "children", "id": 11, "ids": [13]],
                    ["op": "children", "id": 12, "ids": [14]],
                    ["op": "children", "id": 10, "ids": [11, 12]],
                    ["op": "roots", "ids": [10]],
                    ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 300.0, "h": 40.0],
                ], segments: [segmented(10, [11, 12])]))
                XCTAssertNil(p.segments.control(of: 10), "the page's SegmentsMac leaves the tablist authored for \(prop)")
            }
        }

        // (c) The root sidebar (`ExactSidebarController`, `SidebarTable`) spring-loads a root tab through `NSSpringLoadingDestination`
        do {
            let sidebarSource = """
            routes nav
              tab home "/"
              tab saved "/saved"

            component App
              action pick(name: string)
                nav = select(nav, name)
              action follow(url: string)
                nav = go(nav, url)
              action onDrop(e: DragEvent)
                nav = select(nav, "saved")
              view
                main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%" display="flex" flex-direction="column"
                  column flex=1 min-height=0 position="relative"
                    for t in nav.tabs key=t.name
                      column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
                        for e in t.stack key=e.id
                          column navigationKey=`${e.id}` position="absolute" inset=0
                            if e.name == "saved"
                              box width=200 height=120 drop=onDrop dropAccept="x-exact/landmark"
                                text "Saved"
                            else
                              text "Home"
                  row role="tablist" aria-label="Places"
                    button role="tab" aria-controls="panel-home" aria-selected=(nav.tab == "home") press=pick("home") testId="tab-home" flex=1
                      text "Home"
                    button role="tab" aria-controls="panel-saved" aria-selected=(nav.tab == "saved") press=pick("saved") springload=(nav.tab != "saved") testId="tab-saved" flex=1
                      text "Saved"
            """
            let session = ExactApp.shared.makeSession(label: "sidebar-spring-\(UUID().uuidString)")
            sessions.append(session)
            let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 700, height: 500),
                               styleMask: [.titled, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
            win.isReleasedWhenClosed = false
            windows.append(win)
            XCTAssertNil(session.boot(plan: try compile(sidebarSource), size: CGSize(width: 700, height: 500)).error)
            let split = ExactSidebarController(view: ExactView(session: session), autosaveName: nil, minimumPageWidth: 320, sidebar: true)
            split.install(in: win)
            win.layoutIfNeeded()
            XCTAssertEqual(split.table.selectedRow, 0)
            XCTAssertTrue(split.table.registeredDraggedTypes.contains(.init("dev.exact.type.landmark")), "the SidebarTable registers the drag types for its springload tabs")

            let springDest = try XCTUnwrap(split.table as? NSSpringLoadingDestination)
            let row0Rect = split.table.convert(split.table.rect(ofRow: 0), to: nil)
            let row1Rect = split.table.convert(split.table.rect(ofRow: 1), to: nil)
            let info = MockDraggingInfo(
                board: makeBoard([customItem("x-exact/landmark", "1016")]),
                location: NSPoint(x: row1Rect.midX, y: row1Rect.midY),
                window: win,
                sequence: 81
            )
            XCTAssertEqual(springDest.springLoadingEntered?(info), .enabled)
            let cell1 = try XCTUnwrap(split.table.rowView(atRow: 1, makeIfNecessary: false)?.view(atColumn: 0) as? SidebarCell)
            info.mockSpringHighlight = .emphasized
            springDest.springLoadingHighlightChanged(info)
            XCTAssertEqual(cell1.springLoadingHighlight, NSSpringLoadingHighlight.emphasized)

            // Moving to row 0, which does not spring-load, clears the highlight and calls `resetSpringLoading`
            info.location = NSPoint(x: row0Rect.midX, y: row0Rect.midY)
            XCTAssertEqual(springDest.springLoadingUpdated?(info), [])
            XCTAssertEqual(info.resetSpringLoadingCount, 1)
            XCTAssertEqual(cell1.springLoadingHighlight, NSSpringLoadingHighlight.none)

            // Back on row 1, a new incarnation of tab-saved at the same row and renewals restarts the dwell,
            // and the old incarnation's activation does nothing
            info.location = NSPoint(x: row1Rect.midX, y: row1Rect.midY)
            XCTAssertEqual(springDest.springLoadingUpdated?(info), .enabled)
            let savedTabNode = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "tab-saved" })
            savedTabNode.incarnation &+= 1
            springDest.springLoadingActivated(true, draggingInfo: info)
            XCTAssertEqual(split.table.selectedRow, 0, "a new incarnation at the same row stops the old one's activation")
            let resetsBefore = info.resetSpringLoadingCount
            XCTAssertEqual(springDest.springLoadingUpdated?(info), .enabled)
            XCTAssertEqual(info.resetSpringLoadingCount, resetsBefore + 1, "a new incarnation restarts the spring dwell")
            springDest.springLoadingActivated(true, draggingInfo: info)
            XCTAssertEqual(split.table.selectedRow, 1, "a full dwell on the new incarnation selects the Saved tab through SidebarHost.press(row:)")
        }
    }

    func testAgentCrossingOrderingCustomIndexAndEditorEdgeScroll() throws {
        // 1. The agent's release that crosses from A to B, where A's `dragleave` disables B, delivers B's drop before A's leave
        do {
            let src = """
            component App
              state left = false
              state drops = 0
              action onLeave(e: DragEvent)
                left = true
              action onDrop(e: DragEvent)
                drops = drops + 1
              view
                row width=300 height=120
                  box testId="a" width=120 height=100 dragleave=onLeave drop=onDrop dropAccept="x-exact/landmark"
                    text "A"
                  box testId="b" width=120 height=100 disabled=left drop=onDrop dropAccept="x-exact/landmark"
                    text "B"
            """
            let (session, _) = try boot(src, size: CGSize(width: 320, height: 140))
            let agent = Agent(session: session)
            let a = try node(session.presenter, testId: "a"), b = try node(session.presenter, testId: "b")
            let enterReply = agent.tap(["id": Int(a.id), "dragenter": [] as [String], "items": [["type": "x-exact/landmark", "data": "7"]]])
            XCTAssertNil(enterReply["error"], "dragenter on A failed: \(enterReply)")
            let dropReply = agent.tap(["id": Int(b.id), "drop": [] as [String], "items": [["type": "x-exact/landmark", "data": "7"]]])
            XCTAssertNil(dropReply["error"], "B takes the drop before A's dragleave disables it: \(dropReply)")
            XCTAssertEqual(try stateSlot(session, "drops") as? Int, 1)
            XCTAssertEqual(try stateSlot(session, "left") as? Bool, true)
        }
        // 2. The agent's drag of a file and an item delivers the item at index 1, and reads custom data from the first 256 items only
        do {
            let f = try fixtureFile("note.txt", "hi")
            let src = """
            component App
              state firstIdx = -1
              state count = 0
              action onDrop(e: DragEvent)
                count = e.items.length
                firstIdx = match e.items.at(0) { case some(it) => it.index, case none => -1 }
              view
                box testId="t" width=200 height=120 drop=onDrop dropAccept="files,x-exact/landmark"
                  text "T"
            """
            let (session, _) = try boot(src, size: CGSize(width: 240, height: 140))
            let agent = Agent(session: session)
            let t = try node(session.presenter, testId: "t")
            let r1 = agent.tap(["id": Int(t.id), "drop": [f.path], "items": [["type": "x-exact/landmark", "data": "42"]]])
            XCTAssertNil(r1["error"], "\(r1)")
            XCTAssertEqual(try stateSlot(session, "firstIdx") as? Int, 1)
            let r2 = agent.tap(["id": Int(t.id), "drop": Array(repeating: f.path, count: 256), "items": [["type": "x-exact/landmark", "data": "99"]]])
            XCTAssertNil(r2["error"], "\(r2)")
            XCTAssertEqual(try stateSlot(session, "count") as? Int, 0)
        }
        // 3. A drag Exact claims over a native `TextArea`, near the bottom edge of the `DropClipView` around it,
        // scrolls the clip through `NSClipView.scroll(to:)` without `NSApp.currentEvent`
        do {
            let p = Presenter()
            let win = makeWindow(size: CGSize(width: 300, height: 200))
            win.contentView = p.viewport
            win.orderFront(nil)
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["drop"], "props": ["dropAccept": "x-exact/landmark"]],
                ["op": "create", "id": 2, "kind": "textarea", "props": ["value": "hello"]],
                ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 600.0],
                ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 260.0, "h": 560.0],
            ]))
            win.layoutIfNeeded()
            let clip = try XCTUnwrap(p.viewport.contentView as? DropClipView)
            let area = try XCTUnwrap(p.views[2]?.textArea)
            XCTAssertEqual(clip.bounds.origin.y, 0, accuracy: 0.5)
            // In window coordinates the flipped `DropClipView`'s bottom edge is near y = 8, within the 32 pt band
            let bottomPt = NSPoint(x: 100, y: 8)
            let info = MockDraggingInfo(board: makeBoard([customItem("x-exact/landmark", "5")]), location: bottomPt, window: win, sequence: 92)
            XCTAssertEqual(FileDrag.moved(area, info), .copy)
            XCTAssertGreaterThan(clip.bounds.origin.y, 0, "a claimed drag near the DropClipView's bottom edge scrolls it through NSClipView.scroll(to:)")
            let y1 = clip.bounds.origin.y
            XCTAssertTrue(FileDrag.frameForTesting(), "the display link keeps running while the drag is still in the band")
            XCTAssertGreaterThanOrEqual(clip.bounds.origin.y, y1)
            FileDrag.exited(area, info)
        }
    }

    /// A text area in a scroller whose node claims `x-exact/landmark` drags, held near the scroller's bottom edge
    /// until Exact has stepped the clip and armed its next frame
    private func editorScrolledAtEdge(handlers: [String]) throws -> (p: Presenter, clip: DropClipView, area: TextArea, info: MockDraggingInfo) {
        let p = Presenter()
        let win = makeWindow(size: CGSize(width: 300, height: 200))
        win.contentView = p.viewport
        win.orderFront(nil)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": handlers, "props": ["dropAccept": "x-exact/landmark"]],
            ["op": "create", "id": 2, "kind": "textarea", "props": ["value": "hello"]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 600.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 260.0, "h": 560.0],
        ]))
        win.layoutIfNeeded()
        let clip = try XCTUnwrap(p.viewport.contentView as? DropClipView)
        let area = try XCTUnwrap(p.views[2]?.textArea as? TextArea)
        let info = MockDraggingInfo(board: makeBoard([customItem("x-exact/landmark", "5")]), location: NSPoint(x: 100, y: 8), window: win, sequence: 93)
        XCTAssertEqual(FileDrag.moved(area, info), .copy)
        XCTAssertGreaterThan(clip.bounds.origin.y, 0)
        XCTAssertTrue(FileDrag.frameForTesting())
        XCTAssertTrue(FileDrag.frameForTesting(), "a frame over the claimed editor asks for the next")
        return (p, clip, area, info)
    }

    func testEditorEdgeScrollStopsWhenTheEditorRegainsTheDrag() throws {
        let (p, clip, area, info) = try editorScrolledAtEdge(handlers: ["drop"])
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["dropAccept": "none"]]]))
        let held = clip.bounds.origin.y
        _ = FileDrag.frameForTesting()
        XCTAssertFalse(FileDrag.frameForTesting(), "the editor owns the drag again, so Exact stops stepping its clip")
        XCTAssertEqual(clip.bounds.origin.y, held)
        FileDrag.exited(area, info)
    }

    func testEditorEdgeScrollTakesNoStepAfterADragoverHandsTheEditorItsDrags() throws {
        let (p, clip, area, info) = try editorScrolledAtEdge(handlers: ["drop", "dragover"])
        var handedBack = false
        p.onClipboard = { id, kind, _ in
            guard id == 1, kind == 71, !handedBack else { return }
            handedBack = true
            p.apply(wireBatch([["op": "props", "id": 1, "set": ["dropAccept": "none"]]]))
        }
        let held = clip.bounds.origin.y
        _ = FileDrag.frameForTesting()
        XCTAssertTrue(handedBack, "the frame's dragover ran")
        XCTAssertEqual(clip.bounds.origin.y, held, "the frame whose handler hands the editor its drags takes no step")
        _ = FileDrag.frameForTesting()
        XCTAssertEqual(clip.bounds.origin.y, held, "nor does a frame the commit asked for")
        FileDrag.exited(area, info)
    }

    func testAgentItemsWithInvalidValuesKeepTheirPhysicalIndex() throws {
        let f = try fixtureFile("note.txt", "hi")
        let (session, _) = try boot("""
        component App
          state got = "?"
          action onDrop(e: DragEvent)
            got = e.items.map((it) => `${it.index}:${it.type}=${it.data}`).join(",")
          view
            box testId="t" width=200 height=120 drop=onDrop dropAccept="files,x-exact/landmark"
              text "T"
        """, size: CGSize(width: 240, height: 140))
        let agent = Agent(session: session)
        let t = try node(session.presenter, testId: "t")
        let oversized = ["type": "x-exact/landmark", "data": String(repeating: "x", count: DragAccept.maxCustomDataBytes + 1)]
        let mixed = agent.tap(["id": Int(t.id), "drop": [f.path], "items": [["type": "x-exact/Bad", "data": "1"], oversized, ["type": "x-exact/landmark", "data": "7"]]])
        XCTAssertNil(mixed["error"], "\(mixed)")
        XCTAssertEqual(try stateSlot(session, "got") as? String, "3:x-exact/landmark=7")
        // After a file and the words, two values of one type keep their places, the empty one too
        let twoOfOne = agent.tap(["id": Int(t.id), "drop": [f.path], "text": "ok", "items": [["type": "x-exact/landmark", "data": ""], ["type": "x-exact/landmark", "data": "7"]]])
        XCTAssertNil(twoOfOne["error"], "\(twoOfOne)")
        XCTAssertEqual(try stateSlot(session, "got") as? String, "2:x-exact/landmark=,3:x-exact/landmark=7")
        let missing = agent.tap(["id": Int(t.id), "drop": [f.path + ".missing"]])
        XCTAssertEqual(missing["error"] as? String, "drop: \(f.path).missing names no file or folder")
        XCTAssertNil(missing["refused"], "a missing path is no refusal: \(missing)")
        let cut = agent.tap(["id": Int(t.id), "drop": Array(repeating: f.path, count: 255), "items": [oversized, ["type": "x-exact/landmark", "data": "8"]]])
        XCTAssertNil(cut["error"], "\(cut)")
        XCTAssertEqual(try stateSlot(session, "got") as? String, "", "the valid item at index 256 is past the custom window")
        let journal = session.agent(#"{"op":"logs","since":0}"#)
        XCTAssertTrue(journal.contains("drop: skipped 1 custom items past the 256-item limit"), journal)
        XCTAssertTrue(journal.contains("drop: custom item 255 (x-exact/landmark) exceeds 64 KiB"), journal)
        for items in [[["type": "x-exact/landmark"]], ["x-exact/landmark=7"]] as [Any] {
            let malformed = agent.tap(["id": Int(t.id), "drop": [f.path], "items": items])
            XCTAssertEqual(malformed["malformed"] as? Bool, true, "\(malformed)")
        }
    }

    func testTheClipFindsNoSpringOverAnEditorThatKeepsTheDrag() throws {
        let (session, win) = try boot("""
        component App
          state drops = 0
          action took(e: DragEvent)
            drops = drops + 1
          view
            column width="100%" height="100%"
              button testId="zone" drop=took dropAccept="text/plain" springload=true width=300 height=200
                textarea testId="ta" value="keep" width=200 height=60
        """)
        let clip = try XCTUnwrap(session.presenter.viewport.contentView as? DropClipView)
        let area = try XCTUnwrap(try node(session.presenter, testId: "ta").textArea)
        let zone = try node(session.presenter, testId: "zone")
        func words(at point: NSPoint, _ sequence: Int) -> MockDraggingInfo {
            let item = NSPasteboardItem()
            item.setString("words", forType: .string)
            return MockDraggingInfo(board: makeBoard([item]), location: point, window: win, sequence: sequence)
        }
        let overArea = words(at: center(area), 96)
        XCTAssertTrue(FileDrag.fieldKeepsNative(area, overArea), "the text area inserts the text itself")
        XCTAssertEqual(clip.springLoadingEntered(overArea), [], "AppKit reporting to the clip over the editor finds no spring")
        let corner = zone.convert(NSPoint(x: zone.bounds.maxX - 10, y: zone.bounds.maxY - 10), to: nil)
        XCTAssertEqual(clip.springLoadingEntered(words(at: corner, 97)), .enabled, "the button springs where no editor is")
    }

    func testAFieldConcludesTheDropByWhoPerformedIt() throws {
        let (session, win) = try boot("""
        component App
          state rule = "x-exact/landmark"
          state val = "keep"
          state drops = 0
          action took(e: DragEvent)
            drops = drops + 1
            rule = "none"
          action typed(v: string)
            val = v
            rule = "x-exact/landmark"
          view
            column width="100%" height="100%" drop=took dropAccept=rule
              textarea testId="ta" value=val input=typed width=200 height=60
        """)
        let area = try XCTUnwrap(try node(session.presenter, testId: "ta").textArea)
        // Exact performs a drop whose action hands the field back its drags before AppKit concludes it
        let custom = MockDraggingInfo(board: makeBoard([customItem("x-exact/landmark", "5")]), location: center(area), window: win, sequence: 94)
        XCTAssertEqual(area.draggingEntered(custom), .copy)
        XCTAssertTrue(area.performDragOperation(custom))
        waitFor("the drop's action runs") { slot(session, "rule", is: "none") }
        XCTAssertTrue(FileDrag.performed(on: area, custom), "Exact performed it, whatever the binding says by the conclusion")
        area.concludeDragOperation(custom)
        XCTAssertFalse(FileDrag.performed(on: area, custom), "the field's conclusion takes Exact's branch, which spends its record")
        var concludedByAppKit = false
        XCTAssertEqual(area.string, "keep")
        // The field inserts a drag whose input action makes Exact claim drags like it before AppKit concludes it
        let mixed = NSPasteboardItem()
        mixed.setString("words", forType: .string)
        mixed.setData(Data("6".utf8), forType: .init("dev.exact.type.landmark"))
        let both = MockDraggingInfo(board: makeBoard([mixed]), location: center(area), window: win, sequence: 95)
        _ = area.draggingEntered(both)
        XCTAssertTrue(area.performDragOperation(both), "the field inserts the text itself")
        waitFor("the field's input action runs") { slot(session, "rule", is: "x-exact/landmark") }
        XCTAssertTrue(FileDrag.takes(area, both), "Exact would claim the same drag now")
        XCTAssertFalse(FileDrag.performed(on: area, both), "but the field performed this one")
        FileDrag.concludeOnField(area, both) { concludedByAppKit = true }
        XCTAssertTrue(concludedByAppKit, "so AppKit concludes it")
        XCTAssertEqual(try stateSlot(session, "drops") as? Int, 1)
    }
}
#endif
