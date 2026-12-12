// @ref LLP 1094.002 D5 — macOS sidebar rows resolve back to their authored tabs through
// `FileDrag` for hover and release, even when a tab declares `drop` without `springload`.
#if os(macOS)
import AppKit
import XCTest
@testable import ExactDragOut
@testable import ExactKit
@testable import ExactNavigation

final class SidebarDropMacTests: XCTestCase {
    private var windows: [NSWindow] = []
    private var sessions: [ExactSession] = []
    private var boards: [NSPasteboard] = []

    override func setUpWithError() throws {
        _ = NSApplication.shared
    }

    override func tearDown() {
        FileDrag.ended()
        SpringLoadMac.reset()
        OwnDrag.clearActiveTableForTesting()
        for session in sessions { session.destroy() }
        sessions = []
        for win in windows { win.close() }
        windows = []
        for board in boards { board.releaseGlobally() }
        boards = []
        super.tearDown()
    }

    private func makeBoard(_ items: [NSPasteboardItem]) -> NSPasteboard {
        let board = NSPasteboard(name: .init("exact-sidebar-drop-\(UUID().uuidString)"))
        boards.append(board)
        board.clearContents()
        board.writeObjects(items)
        return board
    }

    private func customItem(_ type: String, _ data: String) -> NSPasteboardItem {
        let item = NSPasteboardItem()
        if let apple = DragAccept.appleCustomType(type) {
            item.setData(Data(data.utf8), forType: .init(apple))
        }
        return item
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

    private func stateSlot(_ session: ExactSession, _ name: String) throws -> Any? {
        let raw = session.agent(#"{"op":"state"}"#)
        let obj = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String: Any])
        return (obj["slots"] as? [String: Any])?[name]
    }

    func testDropOnlySidebarTabAcceptsRefusesAndIgnoresRowGap() throws {
        let source = """
        routes nav
          tab photos "/"
          tab saved "/saved"

        component App
          state drops = 0
          state lastTab = ""
          state lastData = ""
          state enters = 0
          state leaves = 0
          action pick(name: string)
            nav = select(nav, name)
          action follow(url: string)
            nav = go(nav, url)
          action onDrop(tab: string, e: DragEvent)
            drops = drops + 1
            lastTab = tab
            lastData = match e.items.at(0) { case some(item) => item.data, case none => "" }
          action onEnter(e: DragEvent)
            enters = enters + 1
          action onLeave(e: DragEvent)
            leaves = leaves + 1
          view
            main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%" display="flex" flex-direction="column"
              column flex=1 min-height=0 position="relative"
                for t in nav.tabs key=t.name
                  column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
                    for e in t.stack key=e.id
                      column navigationKey=`${e.id}` position="absolute" inset=0
                        text t.name
              row role="tablist" aria-label="Places"
                button role="tab" aria-controls="panel-photos" aria-selected=(nav.tab == "photos") press=pick("photos") drop=onDrop("photos") dropAccept="image/png" testId="tab-photos" flex=1
                  text "Photos"
                button role="tab" aria-controls="panel-saved" aria-selected=(nav.tab == "saved") press=pick("saved") drop=onDrop("saved") dropAccept="x-exact/landmark" dragenter=onEnter dragleave=onLeave testId="tab-saved" flex=1
                  text "Saved"
        """
        let session = ExactApp.shared.makeSession(label: "sidebar-drop-\(UUID().uuidString)")
        sessions.append(session)
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 700, height: 500),
                           styleMask: [.titled, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        windows.append(win)
        XCTAssertNil(session.boot(plan: try compile(source), size: CGSize(width: 700, height: 500)).error)
        let split = ExactSidebarController(view: ExactView(session: session), autosaveName: nil, minimumPageWidth: 320, sidebar: true)
        split.install(in: win)
        win.layoutIfNeeded()

        let table = split.table
        XCTAssertTrue(table.registeredDraggedTypes.contains(.init("dev.exact.type.landmark")),
                      "drop-only sidebar tab registers its drag types even without springload")

        let row0Rect = table.convert(table.rect(ofRow: 0), to: nil)
        let row1Rect = table.convert(table.rect(ofRow: 1), to: nil)
        let row0Point = NSPoint(x: row0Rect.midX, y: row0Rect.midY)
        let row1Point = NSPoint(x: row1Rect.midX, y: row1Rect.midY)
        // Below the last row inside the sidebar table: `row(at:) == -1`.
        let belowRowsLocal = NSPoint(x: table.bounds.midX, y: table.rect(ofRow: 1).maxY + 40)
        XCTAssertEqual(table.row(at: belowRowsLocal), -1, "empty space below rows maps to no row")

        // 1. Accepting tab (row 1): hover returns `.copy`, enters once, and release delivers custom data.
        let info = MockDraggingInfo(
            board: makeBoard([customItem("x-exact/landmark", "1016")]),
            location: row1Point,
            window: win,
            sequence: 101
        )
        XCTAssertEqual(table.draggingEntered(info), .copy, "accepting drop-only sidebar tab proposes .copy")
        XCTAssertEqual(try stateSlot(session, "enters") as? Int, 1)

        // 2. Refusing tab (row 0, `dropAccept="image/png"`): hover returns `[]`, fires leave on row 1, release does not drop.
        info.location = row0Point
        XCTAssertEqual(table.draggingUpdated(info), [], "refusing sidebar tab proposes []")
        XCTAssertEqual(try stateSlot(session, "leaves") as? Int, 1, "leaving accepting tab fires dragleave")
        XCTAssertFalse(table.prepareForDragOperation(info), "refusing tab does not prepare drop")
        XCTAssertFalse(table.performDragOperation(info), "refusing tab declines performDragOperation")
        XCTAssertEqual(try stateSlot(session, "drops") as? Int, 0)

        // 3. Re-enter accepting tab, then move into the empty space outside rows (`row(at:) == -1`).
        let gapInfo = MockDraggingInfo(
            board: makeBoard([customItem("x-exact/landmark", "2024")]),
            location: row1Point,
            window: win,
            sequence: 102
        )
        XCTAssertEqual(table.draggingEntered(gapInfo), .copy)
        XCTAssertEqual(try stateSlot(session, "enters") as? Int, 2)

        let belowRowsPoint = table.convert(belowRowsLocal, to: nil)
        gapInfo.location = belowRowsPoint
        XCTAssertEqual(table.draggingUpdated(gapInfo), [], "empty sidebar space outside rows proposes []")
        XCTAssertEqual(try stateSlot(session, "leaves") as? Int, 2, "moving off rows fires dragleave")
        XCTAssertFalse(table.prepareForDragOperation(gapInfo), "gap outside rows prepares no drop")
        XCTAssertFalse(table.performDragOperation(gapInfo), "gap outside rows declines performDragOperation")
        XCTAssertEqual(try stateSlot(session, "drops") as? Int, 0)

        // 4. Release on the accepting tab delivers the drop payload to the authored tab.
        let dropInfo = MockDraggingInfo(
            board: makeBoard([customItem("x-exact/landmark", "4096")]),
            location: row1Point,
            window: win,
            sequence: 103
        )
        XCTAssertEqual(table.draggingEntered(dropInfo), .copy)
        XCTAssertTrue(table.prepareForDragOperation(dropInfo))
        XCTAssertTrue(table.performDragOperation(dropInfo))
        table.concludeDragOperation(dropInfo)
        table.draggingEnded(dropInfo)
        XCTAssertEqual(try stateSlot(session, "drops") as? Int, 1)
        XCTAssertEqual(try stateSlot(session, "lastTab") as? String, "saved")
        XCTAssertEqual(try stateSlot(session, "lastData") as? String, "4096")

        // 5. Moving horizontally out of the sidebar into the detail pane clears hover on draggingExited.
        let exitInfo = MockDraggingInfo(
            board: makeBoard([customItem("x-exact/landmark", "5555")]),
            location: row1Point,
            window: win,
            sequence: 104
        )
        XCTAssertEqual(table.draggingEntered(exitInfo), .copy)
        let leavesBeforeExit = try XCTUnwrap(try stateSlot(session, "leaves") as? Int)
        exitInfo.location = NSPoint(x: row1Rect.maxX + 120, y: row1Rect.midY)
        table.draggingExited(exitInfo)
        XCTAssertEqual(try stateSlot(session, "leaves") as? Int, leavesBeforeExit + 1, "exiting sidebar horizontally fires dragleave")
    }

    func testSidebarCombinesSpringloadTabAndDropOnlyTabInSameList() throws {
        let source = """
        routes nav
          tab home "/"
          tab saved "/saved"
          tab archive "/archive"

        component App
          state drops = 0
          action pick(name: string)
            nav = select(nav, name)
          action follow(url: string)
            nav = go(nav, url)
          action onDrop(e: DragEvent)
            drops = drops + 1
          view
            main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%" display="flex" flex-direction="column"
              column flex=1 min-height=0 position="relative"
                for t in nav.tabs key=t.name
                  column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
                    for e in t.stack key=e.id
                      column navigationKey=`${e.id}` position="absolute" inset=0
                        text t.name
              row role="tablist" aria-label="Places"
                button role="tab" aria-controls="panel-home" aria-selected=(nav.tab == "home") press=pick("home") testId="tab-home" flex=1
                  text "Home"
                button role="tab" aria-controls="panel-saved" aria-selected=(nav.tab == "saved") press=pick("saved") springload=(nav.tab != "saved") testId="tab-saved" flex=1
                  text "Saved"
                button role="tab" aria-controls="panel-archive" aria-selected=(nav.tab == "archive") press=pick("archive") drop=onDrop dropAccept="x-exact/landmark" testId="tab-archive" flex=1
                  text "Archive"
        """
        let session = ExactApp.shared.makeSession(label: "sidebar-mixed-\(UUID().uuidString)")
        sessions.append(session)
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 700, height: 500),
                           styleMask: [.titled, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        windows.append(win)
        XCTAssertNil(session.boot(plan: try compile(source), size: CGSize(width: 700, height: 500)).error)
        let split = ExactSidebarController(view: ExactView(session: session), autosaveName: nil, minimumPageWidth: 320, sidebar: true)
        split.install(in: win)
        win.layoutIfNeeded()

        let table = split.table
        let springDest = try XCTUnwrap(table as? NSSpringLoadingDestination)
        let row1Rect = table.convert(table.rect(ofRow: 1), to: nil)
        let row2Rect = table.convert(table.rect(ofRow: 2), to: nil)
        let row1Point = NSPoint(x: row1Rect.midX, y: row1Rect.midY)
        let row2Point = NSPoint(x: row2Rect.midX, y: row2Rect.midY)

        // Row 1 (springload-only): springs without proposing a drop.
        let springInfo = MockDraggingInfo(board: makeBoard([customItem("x-exact/landmark", "7")]), location: row1Point, window: win, sequence: 201)
        XCTAssertEqual(table.draggingEntered(springInfo), [])
        XCTAssertEqual(springDest.springLoadingEntered?(springInfo), .enabled)
        springDest.springLoadingActivated(true, draggingInfo: springInfo)
        XCTAssertEqual(table.selectedRow, 1, "springload-only row activates its tab")

        // Row 2 (drop-only): accepts matching drag without spring-loading, refuses non-matching drag.
        let dropInfo = MockDraggingInfo(board: makeBoard([customItem("x-exact/landmark", "9")]), location: row2Point, window: win, sequence: 202)
        XCTAssertEqual(table.draggingEntered(dropInfo), .copy)
        XCTAssertEqual(springDest.springLoadingEntered?(dropInfo), [])
        XCTAssertTrue(table.prepareForDragOperation(dropInfo))
        XCTAssertTrue(table.performDragOperation(dropInfo))
        XCTAssertEqual(try stateSlot(session, "drops") as? Int, 1)

        let wrongInfo = MockDraggingInfo(board: makeBoard([customItem("x-exact/other", "9")]), location: row2Point, window: win, sequence: 203)
        XCTAssertEqual(table.draggingEntered(wrongInfo), [])
        XCTAssertFalse(table.performDragOperation(wrongInfo))
        XCTAssertEqual(try stateSlot(session, "drops") as? Int, 1)
    }
}
#endif
