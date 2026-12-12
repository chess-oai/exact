#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

final class DataTableMacTests: XCTestCase {
    private func withWindow(_ plan: Data, named name: String? = nil, painted: Bool = false,
                            _ body: (Presenter, NSWindow, NodeView) throws -> Void) throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "data-table")
        let size = CGSize(width: 500, height: 300)
        let window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        if let name { XCTAssertTrue(window.setFrameAutosaveName(name)) }
        defer {
            session.destroy()
            if name != nil { window.setFrameAutosaveName("") }
            window.close()
        }
        let presenter = session.presenter
        presenter.tables.painted = painted
        window.contentView = ExactView(session: session)
        window.layoutIfNeeded()
        XCTAssertNil(session.boot(plan: plan, size: size).error)
        presenter.settlePump()
        let people = try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == "people" })
        try body(presenter, window, people)
    }

    func testPressingAHeaderExposesTheNewSortDirectionAndRowOrder() throws {
        let plan = try TableFixture.plan("""
        component App
          state step = 0
          derive direction = step == 0 ? "ascending" : (step == 1 ? "descending" : (step == 2 ? "other" : "none"))
          derive names = step == 0 ? ["Ada", "Lin"] : ["Lin", "Ada"]
          action sort
            step = (step + 1) % 4
          view
            table testId="people"
              thead
                tr
                  th testId="name" press=sort aria-sort=direction
                    text "Name"
                  th testId="team"
                    text "Team"
              tbody
                for name in names key=name
                  tr
                    td testId=name
                      text name
                    td
                      text "Engineering"

        """)
        try withWindow(plan, painted: true) { presenter, _, people in
            let name = try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == "name" })
            func firstName() -> String? { people.tableCell(row: 1, column: 0)?.props["testId"] }
            let team = try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == "team" })
            func direction(_ node: NodeView) -> String? {
                node.accessibilityAttributeValue(.sortDirection) as? String
            }
            XCTAssertEqual(firstName(), "Ada")
            XCTAssertEqual(name.accessibilitySortDirection(), .ascending)
            XCTAssertTrue(name.accessibilityAttributeNames().contains(.sortDirection))
            XCTAssertEqual(direction(name), NSAccessibility.SortDirectionValue.ascending.rawValue)
            XCTAssertFalse(team.accessibilityAttributeNames().contains(.sortDirection))
            XCTAssertNil(direction(team))
            func pressHeader() {
                XCTAssertTrue(name.accessibilityPerformPress())
                let pressed = expectation(description: "AppKit delivered the header press")
                DispatchQueue.main.async { pressed.fulfill() }
                wait(for: [pressed], timeout: 2)
                presenter.settlePump()
            }
            pressHeader()
            XCTAssertEqual(firstName(), "Lin")
            XCTAssertEqual(name.accessibilitySortDirection(), .descending)
            XCTAssertEqual(direction(name), NSAccessibility.SortDirectionValue.descending.rawValue)
            pressHeader()
            XCTAssertEqual(direction(name), NSAccessibility.SortDirectionValue.unknown.rawValue)
            pressHeader()
            XCTAssertFalse(name.accessibilityAttributeNames().contains(.sortDirection))
            XCTAssertNil(direction(name))
        }
    }

    private static let people = """
        component App
          state up = true
          derive names = up ? ["Ada", "Lin"] : ["Lin", "Ada"]
          action sort
            up = !up
          view
            table testId="people"
              thead
                tr
                  th testId="name" press=sort aria-sort=(up ? "ascending" : "descending")
                    text "Name"
                  th
                    text "Team"
              tbody
                for name in names key=name
                  tr
                    td testId=name
                      text name
                      text "Writes about public transit and neighborhood parks."
                    td
                      text "Engineering"

        """

    /// A drag over a native data table's cell is its authored row's, though
    /// AppKit holds the cell in a view of its own, when the table's clip view
    /// is the drag's one destination over it (LLP 1094.000 D15).
    func testADragOverANativeTablesCellIsItsRowsDrop() throws {
        let plan = try TableFixture.plan("""
        component App
          state up = true
          state log = ""
          derive names = up ? ["Ada", "Lin"] : ["Lin", "Ada"]
          action sort
            up = !up
          action entered(name: string)
            log = `${log}enter ${name};`
          action dropped(name: string, e: DragEvent)
            log = `${log}drop ${name} ${e.text};`
          view
            table testId="people"
              thead
                tr
                  th testId="name" press=sort aria-sort=(up ? "ascending" : "descending")
                    text "Name"
                  th
                    text "Team"
              tbody
                for name in names key=name
                  tr dragenter=entered(name) drop=dropped(name)
                    td testId=name
                      text name
                    td
                      text "Engineering"

        """)
        try withWindow(plan) { presenter, window, people in
            func table(in view: NSView) -> NSTableView? {
                if let found = view as? NSTableView { return found }
                return view.subviews.lazy.compactMap { table(in: $0) }.first
            }
            let native = try XCTUnwrap(table(in: presenter.viewport), "a native table")
            let clip = try XCTUnwrap(native.enclosingScrollView?.contentView as? DropClipView)
            XCTAssertTrue(clip.isDestination)
            let lin = try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == "Lin" })
            let point = lin.convert(NSPoint(x: lin.bounds.midX, y: lin.bounds.midY), to: nil)
            let board = NSPasteboard(name: .init("exact-test-\(UUID().uuidString)"))
            board.clearContents()
            board.setString("Mount Fuji", forType: .string)
            let info = TableDragInfo(board: board, location: point, window: window)
            XCTAssertEqual(clip.draggingUpdated(info), .copy, "the row under the cell takes it")
            XCTAssertTrue(clip.performDragOperation(info))
            clip.draggingEnded(info)
            presenter.settlePump()
            let state = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(presenter.session!.agent(#"{"op":"state"}"#).utf8)) as? [String: Any])
            XCTAssertEqual((state["slots"] as? [String: Any])?["log"] as? String, "enter Lin;drop Lin Mount Fuji;")
            board.releaseGlobally()
        }
    }

    func testAnAuthoredSortableTableHasResizableAppKitColumns() throws {
        try withWindow(TableFixture.plan(Self.people)) { presenter, window, people in
            let name = try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == "name" })
            func firstName() -> String? { people.tableCell(row: 1, column: 0)?.props["testId"] }
            XCTAssertEqual(firstName(), "Ada")
            presenter.press(name.id)
            presenter.settlePump()
            XCTAssertEqual(firstName(), "Lin")
            func table(in view: NSView) -> NSTableView? {
                if let found = view as? NSTableView { return found }
                return view.subviews.lazy.compactMap { table(in: $0) }.first
            }
            let native = try XCTUnwrap(table(in: presenter.viewport), "A sortable two-column table needs an AppKit header")
            XCTAssertEqual(native.tableColumns.map(\.title), ["Name", "Team"])
            XCTAssertEqual(native.numberOfRows, 2)
            XCTAssertNotNil(native.headerView)
            XCTAssertTrue(native.allowsColumnResizing)
            let first = try XCTUnwrap(native.tableColumns.first)
            let lin = try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == "Lin" })
            let cell = try XCTUnwrap(native.view(atColumn: 0, row: 0, makeIfNecessary: true))
            XCTAssertTrue(lin.isDescendant(of: cell), "the row contains the authored cell")
            let header = try XCTUnwrap(native.headerView)
            let headerBox = header.headerRect(ofColumn: 0)
            let middle = header.convert(NSPoint(x: headerBox.midX, y: headerBox.midY), to: nil)
            let content = try XCTUnwrap(window.contentView)
            let hit = try XCTUnwrap(content.hitTest(middle))
            XCTAssertTrue(hit === header || hit.isDescendant(of: header), "the visible header receives the click")
            let previousHeight = lin.bounds.height
            first.width = 100
            presenter.settlePump()
            XCTAssertEqual(lin.grid?.layout.width ?? 0, 100, accuracy: 0.5)
            XCTAssertGreaterThan(lin.bounds.height, previousHeight, "text wraps at the resized column width")
            let point = header.convert(NSPoint(x: header.headerRect(ofColumn: 0).midX, y: header.bounds.midY), to: nil)
            func mouse(_ type: NSEvent.EventType, _ point: NSPoint) throws -> NSEvent {
                try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1))
            }
            NSApp.postEvent(try mouse(.leftMouseUp, point), atStart: true)
            header.mouseDown(with: try mouse(.leftMouseDown, point))
            presenter.settlePump()
            XCTAssertEqual(firstName(), "Ada")
            XCTAssertEqual(first.width, 100, accuracy: 0.5)
            XCTAssertEqual(native.sortDescriptors.first?.ascending, true)
            let edge = header.convert(NSPoint(x: header.headerRect(ofColumn: 0).maxX - 1, y: header.bounds.midY), to: nil)
            let end = NSPoint(x: edge.x + 36, y: edge.y)
            NSApp.postEvent(try mouse(.leftMouseUp, end), atStart: true)
            NSApp.postEvent(try mouse(.leftMouseDragged, end), atStart: true)
            header.mouseDown(with: try mouse(.leftMouseDown, edge))
            presenter.settlePump()
            XCTAssertGreaterThan(first.width, 120)
            XCTAssertEqual(lin.bounds.width, first.width, accuracy: 0.5)
            XCTAssertEqual(firstName(), "Ada", "dragging the divider does not sort")
        }
    }

    func testANativeColumnTitleKeepsTheHiddenRun() throws {
        try withWindow(TableFixture.plan(Self.people)) { p, _, people in
            let head = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "name" })
            let words = try XCTUnwrap(head.childNodes.first)
            p.apply(wireBatch([
                ["op": "props", "id": words.id, "clear": ["text"]],
                paragraphWithHiddenRun(Int(words.id), before: "Name", hidden: " (full)", after: ""),
            ]))
            let native = try XCTUnwrap(p.dataTables.native(people))
            let column = try XCTUnwrap(native.tableColumns.first)
            XCTAssertEqual(column.title, "Name (full)")
        }
    }

    func testReversingColumnsKeepsEachNativeHeaderOverItsCells() throws {
        let plan = try TableFixture.plan(Self.people.replacingOccurrences(of: "table testId=", with: "table direction=\"rtl\" testId="))
        try withWindow(plan) { p, _, people in
            let table = try XCTUnwrap(p.dataTables.native(people))
            XCTAssertEqual(table.tableColumns.map(\.title), ["Team", "Name"])
            let authorCell = try XCTUnwrap(people.tableCell(row: 1, column: 0))
            let nativeCell = try XCTUnwrap(table.view(atColumn: 1, row: 0, makeIfNecessary: true))
            XCTAssertTrue(authorCell.isDescendant(of: nativeCell))
            p.tables.painted = true
            p.settlePump()
            XCTAssertNil(p.dataTables.native(people))
            let row = try XCTUnwrap(authorCell.nodeSuperview)
            XCTAssertTrue(row.childNodes.first === authorCell)
            XCTAssertFalse(row.isHidden)
        }
    }

    func testTheTableKeepsAnAuthoredHeaderBackground() throws {
        let source = Self.people.replacingOccurrences(of: "th testId=", with: "th background-color=\"#205080\" testId=")
        try withWindow(TableFixture.plan(source)) { p, _, people in
            XCTAssertNil(p.dataTables.native(people))
            let name = try XCTUnwrap(people.tableCell(row: 0, column: 0))
            XCTAssertFalse(name.isHiddenOrHasHiddenAncestor)
        }
    }

    func testOnlyTheNamedWindowThatWasResizedRestoresTheWidth() throws {
        let plan = try TableFixture.plan(Self.people)
        let resized = UUID().uuidString, other = UUID().uuidString
        defer {
            for name in [resized, other] {
                UserDefaults.standard.removeObject(forKey: "Exact.tableColumnWidths." + name)
                NSWindow.removeFrame(usingName: name)
            }
        }
        func open(_ name: String, _ body: (NSTableColumn, NodeView) -> Void) throws {
            try withWindow(plan, named: name) { p, _, node in
                let table = try XCTUnwrap(p.dataTables.native(node))
                body(try XCTUnwrap(table.tableColumns.first), try XCTUnwrap(node.tableCell(row: 1, column: 0)))
            }
        }
        try open(resized) { column, _ in column.width = 113 }
        try open(other) { column, cell in
            XCTAssertNotEqual(column.width, 113)
            XCTAssertEqual(cell.frame.width, column.width, accuracy: 0.5)
        }
        try open(resized) { column, cell in
            XCTAssertEqual(column.width, 113)
            XCTAssertEqual(cell.frame.width, 113, accuracy: 0.5)
        }
    }

    /// A plain table with authored `aria-rowcount` / `aria-rowindex` retains its
    /// authored `AXTable` rather than projecting into `NSTableView`, and
    /// dynamically updates reported row counts, indices and cell lookups.
    func testWindowedTableWithAuthoredRowNumbersSkipsNativeProjectionAndUpdates() throws {
        let plan = try TableFixture.plan("""
        component App
          state total = 1000
          state start = 40
          action shift
            total = 2500
            start = 80
          view
            column
              button "Shift" press=shift testId="shift"
              table testId="people" aria-rowcount=total
                thead
                  tr testId="r-head"
                    th
                      text "Name"
                    th
                      text "Team"
                tbody
                  tr testId="r-first" aria-rowindex=start
                    td testId="ada"
                      text "Ada"
                    td
                      text "Core"
                  tr testId="r-second" aria-rowindex=(start + 1)
                    td testId="lin"
                      text "Lin"
                    td
                      text "Core"
              column role="listbox" aria-label="Items"
                text "Item 5" role="option" aria-posinset=5 aria-setsize=100
        """)
        try withWindow(plan, painted: false) { presenter, _, people in
            XCTAssertNil(presenter.dataTables.native(people), "windowed table must not project into NSTableView")
            let rFirst = try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == "r-first" })
            let ada = try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == "ada" })
            let lin = try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == "lin" })
            let shift = try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == "shift" })

            XCTAssertEqual(people.accessibilityRowCount(), 1000)
            XCTAssertEqual(rFirst.accessibilityIndex(), 39)
            XCTAssertEqual(ada.accessibilityRowIndexRange(), NSRange(location: 39, length: 1))
            XCTAssertTrue(people.accessibilityCell(forColumn: 0, row: 39) as AnyObject === ada)
            XCTAssertTrue(people.accessibilityCell(forColumn: 0, row: 40) as AnyObject === lin)
            XCTAssertNil(people.accessibilityCell(forColumn: 0, row: 1))

            presenter.press(shift.id)
            presenter.settlePump()
            XCTAssertEqual(people.accessibilityRowCount(), 2500)
            XCTAssertEqual(rFirst.accessibilityIndex(), 79)
            XCTAssertEqual(ada.accessibilityRowIndexRange(), NSRange(location: 79, length: 1))
            XCTAssertTrue(people.accessibilityCell(forColumn: 0, row: 79) as AnyObject === ada)
            XCTAssertNil(people.accessibilityCell(forColumn: 0, row: 39))
        }
    }
}
/// A drag of plain text at `location` in `window`, from a source allowing a copy.
private final class TableDragInfo: NSObject, NSDraggingInfo {
    let board: NSPasteboard, location: NSPoint
    weak var window: NSWindow?
    init(board: NSPasteboard, location: NSPoint, window: NSWindow) { self.board = board; self.location = location; self.window = window }
    var draggingDestinationWindow: NSWindow? { window }
    var draggingSourceOperationMask: NSDragOperation { .copy }
    var draggingLocation: NSPoint { location }
    var draggedImageLocation: NSPoint { location }
    var draggedImage: NSImage? { nil }
    var draggingPasteboard: NSPasteboard { board }
    var draggingSource: Any? { nil }
    var draggingSequenceNumber: Int { 1 }
    func slideDraggedImage(to screenPoint: NSPoint) {}
    var draggingFormation: NSDraggingFormation = .default
    var animatesToDestination = false
    var numberOfValidItemsForDrop = 1
    func enumerateDraggingItems(options enumOpts: NSDraggingItemEnumerationOptions = [], for view: NSView?, classes classArray: [AnyClass], searchOptions: [NSPasteboard.ReadingOptionKey: Any] = [:], using block: @escaping (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void) {}
    var springLoadingHighlight: NSSpringLoadingHighlight { .none }
    func resetSpringLoading() {}
}
#endif
