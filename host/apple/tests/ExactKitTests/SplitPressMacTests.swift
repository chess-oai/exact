// @ref LLP 1127 D1, D16, LLP 1078 — a row's press travels with the batch it made (`Batch.splitPress`): the split marks
// the row whose press the detail is, by the item it picked.
#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

extension SplitMacTests {
    /// The library's root route shows placeholder A until `load` swaps it for B, a box of many plain texts. Its
    /// list's rows: two push a book, `row-big` pushes a detail of many texts, `refresh` only counts, `tidy` removes
    /// itself, and `row-link` is a link whose `navigate` opens an unlinked big detail. The header's
    /// `counter` counts, `tally` shows both counts, and `show-early` mounts a list before it, its row `early-z` current.
    private func pressSource() -> String {
        let lines = (1...16).map { "\"\($0)\"" }.joined(separator: ", ")
        var source = app(tabs: false)
            .replacingOccurrences(of: "notes \"/notes/:id\"", with: "notes \"/notes/:id\"\n    big \"/big/:id\"\n    shortcut \"/to-c\"")
            .replacingOccurrences(of: "  action follow(url: string)\n    nav = go(nav, url)\n", with: """
              action follow(url: string)
                if url == "/to-c"
                  nav = push(nav, path("big", "c"))
                else
                  nav = go(nav, url)

            """)
            .replacingOccurrences(of: "  action count\n    counted = counted + 1\n", with: """
              action count
                counted = counted + 1
              action load
                ready = true
              action refresh
                refreshed = refreshed + 1
              action tidy
                tidied = true
              action showEarly
                early = true
              action openBig
                nav = push(nav, path("big", "x"))

            """)
            .replacingOccurrences(of: "  state counted = 0\n", with: "  state counted = 0\n  state ready = false\n  state refreshed = 0\n  state tidied = false\n  state early = false\n")
        source = replacing("text \"Library\" role=\"heading\"", with: [
            "text \"Library\" role=\"heading\" aria-level=1 flex=1 testId=\"title-library\"",
            "button press=load testId=\"load\"", "  text \"Load\"",
            "button press=count testId=\"counter\"", "  text \"Count\"",
            "text `${counted} ${refreshed}` testId=\"tally\"",
            "button press=showEarly testId=\"show-early\"", "  text \"Early\"",
        ], in: source)
        source = replacing("list testId=\"books\"", with: [
            "if !ready", "  column navigationSplit=\"placeholder\" testId=\"own-a\"", "    text \"Loading\"",
            "if ready", "  column navigationSplit=\"placeholder\" testId=\"own-b\"", "    for n in [\(lines)] key=n", "      text `Pick a book ${n}`",
            "if early", "  list testId=\"early\"", "    button press=follow(path(\"book\", \"z\")) aria-current=\"page\" testId=\"early-z\"", "      text \"Z\"",
            "list testId=\"books\" flex=1 min-height=0",
        ], in: source)
        source = replacing("for id in [\"a\", \"b\", \"c\"] key=id", with: [
            "button press=openBig testId=\"row-big\"", "  text \"Big\"",
            "button press=refresh testId=\"refresh\"", "  text \"Refresh\"",
            "if !tidied", "  button press=tidy testId=\"tidy\"", "    text \"Tidy\"",
            "link href=\"/to-c\" testId=\"row-link\"", "  text \"To C\"",
            "for id in [\"a\", \"b\"] key=id",
        ], in: source)
        source = replacing("link href=path(\"book\", id) testId=`row-${id}`", with: ["button press=follow(path(\"book\", id)) testId=`row-${id}`"], in: source)
        return replacing("if e.name == \"notes\"", with: [
            "if e.name == \"big\"", "  column navigationKey=`${e.id}` position=\"absolute\" inset=0 testId=\"route-big\"",
            "    for n in [\(lines)] key=n", "      text `Line ${n}`",
            "if e.name == \"notes\"",
        ], in: source)
    }

    /// The library's list painted and windowed, four hundred rows long, each row a pressable box (a control's row is
    /// never rebound, LLP 1078) whose press pushes one detail that no link names. The app marks its last row current.
    private func reboundSource() -> String {
        let items = (0..<400).map(String.init).joined(separator: ", ")
        var source = app(tabs: false)
            .replacingOccurrences(of: "notes \"/notes/:id\"", with: "notes \"/notes/:id\"\n    big \"/big/:id\"")
            .replacingOccurrences(of: "  action count\n    counted = counted + 1\n", with: "  action count\n    counted = counted + 1\n  action openBig\n    nav = push(nav, path(\"big\", \"x\"))\n")
        source = replacing("list testId=\"books\"", with: ["list virtualized=true estimated-item-height=32 flex=1 min-height=0 testId=\"books\""], in: source)
        source = replacing("for id in [\"a\", \"b\", \"c\"] key=id", with: ["for id in [\(items)] key=id"], in: source)
        source = replacing("link href=path(\"book\", id) testId=`row-${id}`", with: ["row press=openBig aria-current=(id == 399 ? \"page\" : \"false\") testId=`row-${id}`"], in: source)
        return replacing("if e.name == \"notes\"", with: [
            "if e.name == \"big\"", "  column navigationKey=`${e.id}` position=\"absolute\" inset=0 testId=\"route-big\"", "    text \"Big detail\"",
            "if e.name == \"notes\"",
        ], in: source)
    }

    /// LLP 1078, LLP 1127 D16: a row's credit names the item its press picked, so once the list rebinds that row's
    /// view to another item (`renew`), no row is marked, the app's current one included, as the press still owns the
    /// detail, which keeps its place in the pane.
    func testAPressCreditGoesWithItsItemWhenTheRowsViewShowsAnother() throws {
        let session = try boot(tabs: false, size: CGSize(width: 1000, height: 500), source: reboundSource())
        session.runtime.useRowReuse(true)
        session.presenter.tables.painted = true
        _ = compose(ExactView(session: session), width: 1000, sidebar: false)
        let split = session.presenter.navigationHost.split, list = try node("books")
        settle("the painted list") { session.presenter.tables.feeds[list.id] == nil && has("row-0") }
        let a = try node("row-0")
        session.presenter.press(a.id)
        XCTAssertTrue(try node("route-big").superview === split.detailPane)
        let marked = try XCTUnwrap((split.summary["marked"] as? Int).flatMap { session.presenter.views[UInt32($0)] }, "a row is marked")
        XCTAssertTrue(a.isDescendant(of: marked), "the pressed one")
        // The row's view leaves the window with nothing focused in it, and comes back as another item: the list's
        // end is farther from the row than the three viewports a Mac's list keeps mounted at rest
        window?.makeFirstResponder(nil)
        let scroll = try XCTUnwrap(list.scroll), clip = scroll.contentView
        clip.scroll(to: NSPoint(x: 0, y: (scroll.documentView?.frame.height ?? 0) - clip.bounds.height))
        scroll.reflectScrolledClipView(clip)
        settle("the pressed row's view rebound") { session.presenter.views[a.id].map { $0.props["testId"] != "row-0" } ?? false }
        XCTAssertTrue(has("row-399"), "the app's current row is mounted")
        XCTAssertTrue(split.summary["marked"] is NSNull, "no item the press did not pick is marked")
        XCTAssertTrue(try node("route-big").superview === split.detailPane, "the detail keeps its pane")
    }

    /// LLP 1127 D1: a batch that swaps the root route's placeholder A for B shows B as it applies, and commits
    /// beside it land in turn. A row's press marks its row, in the table too; a row whose press writes no router and
    /// removes itself leaves the detail's row selected; a link row whose `navigate` opens an unlinked detail is that
    /// detail's row; and a press's row counts only in its own list, so an earlier list that becomes the split's
    /// shows its current row.
    func testARowsPressTravelsWithItsBatch() throws {
        let session = try boot(tabs: false, size: CGSize(width: 1000, height: 500), source: pressSource())
        let columns = compose(ExactView(session: session), width: 1000, sidebar: false)
        let split = session.presenter.navigationHost.split, pane = columns.detailPane
        let feed = try XCTUnwrap(session.presenter.tables.feeds[try node("books").id])
        func index(_ testId: String) -> Int? { (0..<feed.table.numberOfRows).first { feed.row(at: $0).flatMap(feed.pressing)?.props["testId"] == testId } }
        func pressRow(_ testId: String) throws { XCTAssertTrue(feed.pressRow(try XCTUnwrap(index(testId), testId)), testId) }
        XCTAssertTrue(try node("own-a").superview === pane)

        session.presenter.press(try node("load").id)
        XCTAssertTrue(try node("own-b").superview === pane, "B shows as its batch applies")
        session.presenter.press(try node("counter").id)
        try pressRow("refresh")
        XCTAssertEqual(try node("tally").props["text"], "1 1")
        XCTAssertTrue(try node("own-b").superview === pane, "a row's press that writes no router leaves the pane")

        try pressRow("row-big")
        XCTAssertTrue(try node("route-big").superview === pane)
        let big = try node("row-big")
        XCTAssertEqual(split.summary["row"] as? Int, Int(big.id), "the pressed row is the detail's")
        XCTAssertEqual(feed.table.selectedRow, index("row-big"), "and the table's selected row")

        try pressRow("tidy")
        XCTAssertFalse(has("tidy"))
        XCTAssertEqual(split.summary["row"] as? Int, Int(big.id))
        XCTAssertEqual(feed.table.selectedRow, index("row-big"))

        try pressRow("row-link")
        let link = try node("row-link")
        XCTAssertEqual(split.summary["row"] as? Int, Int(link.id), "the link's row is the detail's")
        XCTAssertEqual(feed.table.selectedRow, index("row-link"), "and the table's selected row")

        session.presenter.press(try node("show-early").id)
        XCTAssertEqual(split.summary["row"] as? Int, Int(try node("early-z").id))
    }

    /// A two-tab split app whose primary tab's table is virtualized (400 rows) and whose second tab has its own
    /// split list, so tests can cover rebound selection across non-routing clicks, switching to another split and
    /// returning, and a press whose own batch rebinds its row.
    private func keyedTableSplitSource() -> String {
        let items = (0..<400).map(String.init).joined(separator: ", ")
        return """
        routes nav
          tab library "/"
            big "/big/:id"
          tab other "/other"
            note "/note/:id"

        component App
          state refreshes = 0
          action pick(name: string)
            nav = select(nav, name)
          action follow(url: string)
            nav = go(nav, url)
          action back
            nav = back(nav)
          action openBig(id: string)
            nav = push(nav, path("big", id))
          action refresh
            refreshes = refreshes + 1
          action openNote(id: string)
            nav = push(nav, path("note", id))
          view
            main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow testId="app" width="100%" height="100%" display="flex" flex-direction="column"
              column flex=1 min-height=0 position="relative"
                for t in nav.tabs key=t.name
                  column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
                    for e in t.stack key=e.id
                      if e.name == "library"
                        column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column" testId="route-library"
                          header display="flex"
                            text `Library ${refreshes}` role="heading" aria-level=1 testId="title-library"
                            button press=refresh testId="header-refresh"
                              text "Refresh"
                          list virtualized=true estimated-item-height=32 flex=1 min-height=0 testId="books"
                            for id in [\(items)] key=id
                              row press=openBig(`${id}`) height=32 testId=`row-${id}`
                                text `Book ${id}`
                      if e.name == "big"
                        column navigationKey=`${e.id}` position="absolute" inset=0 testId=`route-big-${e.params.id}`
                          text `Big ${e.params.id}`
                      if e.name == "other"
                        column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column" testId="route-other"
                          list testId="notes" flex=1 min-height=0
                            for id in ["x", "y"] key=id
                              row press=openNote(id) height=32 testId=`note-${id}`
                                text `Note ${id}`
                      if e.name == "note"
                        column navigationKey=`${e.id}` position="absolute" inset=0 testId=`route-note-${e.params.id}`
                          text `Note detail ${e.params.id}`
              row role="tablist"
                button press=pick("library") role="tab" aria-controls="panel-library" aria-selected=(nav.tab == "library") testId="tab-library"
                  text "Library"
                button press=pick("other") role="tab" aria-controls="panel-other" aria-selected=(nav.tab == "other") testId="tab-other"
                  text "Other"
        """
    }

    /// Crediting a Mac split table press by its item key survives `renew` across: (1) clicking a row whose press
    /// writes no router, and (2) returning to the split after another split told its own table.
    func testReboundTableRowKeepsSelectionAcrossNonRoutingClickAndAnotherSplit() throws {
        let session = try boot(tabs: true, size: CGSize(width: 1000, height: 500), source: keyedTableSplitSource())
        session.runtime.useRowReuse(true)
        let columns = compose(ExactView(session: session), width: 1000, sidebar: false)
        let list = try node("books")
        let feed = try XCTUnwrap(session.presenter.tables.feeds[list.id])
        settle("initial windowed rows") { self.has("row-0") && feed.row(at: 0) != nil }
        let firstView = try node("row-0").id

        // Open detail for item 0.
        XCTAssertTrue(feed.pressRow(0))
        XCTAssertTrue(try node("route-big-0").superview === columns.detailPane)
        XCTAssertEqual(feed.table.selectedRow, 0)
        XCTAssertEqual(feed.selectedKey, "n:0")

        // Scroll to the end so row-0's view is rebound (`renew`) to another item.
        window?.makeFirstResponder(nil)
        let scroll = try XCTUnwrap(list.scroll), clip = scroll.contentView
        clip.scroll(to: NSPoint(x: 0, y: (scroll.documentView?.frame.height ?? 0) - clip.bounds.height))
        scroll.reflectScrolledClipView(clip)
        settle("row-0 view rebound and row-398 mounted") {
            (session.presenter.views[firstView].map { $0.props["testId"] != "row-0" } ?? true)
                && feed.row(at: 398) != nil
        }

        // Case 1: AppKit selects a clicked non-routing row (398), and a non-routing press in this split list
        // restores selection to rebound item 0 instead of leaving row 398 selected beside the detail.
        feed.table.selectRowIndexes(IndexSet(integer: 398), byExtendingSelection: false)
        XCTAssertEqual(feed.table.selectedRow, 398)
        let refreshButton = try node("header-refresh")
        session.presenter.press(refreshButton.id, splitList: list.id)
        XCTAssertEqual(try node("title-library").props["text"], "Library 1")
        XCTAssertTrue(try node("route-big-0").superview === columns.detailPane)
        XCTAssertEqual(feed.table.selectedRow, 0, "non-routing row click restores rebound item 0")
        XCTAssertEqual(feed.selectedKey, "n:0")

        // Case 2: Switch to the other tab's split (which tells its own table), clear our table as if another
        // split touched it, then return to library and confirm item 0 is selected again.
        session.presenter.press(try node("tab-other").id)
        let otherFeed = try XCTUnwrap(session.presenter.tables.feeds[try node("notes").id])
        XCTAssertTrue(otherFeed.pressRow(0))
        XCTAssertEqual(otherFeed.table.selectedRow, 0)
        feed.show(selected: nil)
        XCTAssertEqual(feed.table.selectedRow, -1)

        session.presenter.press(try node("tab-library").id)
        XCTAssertTrue(try node("route-big-0").superview === columns.detailPane)
        XCTAssertEqual(feed.table.selectedRow, 0, "returning to split restores rebound item 0")
        XCTAssertEqual(feed.selectedKey, "n:0")
    }

    /// Case 3: a press whose own batch rebinds (`renew`) its pressed row still credits its item key and keeps it selected.
    func testPressWhoseOwnBatchRebindsRowKeepsItemSelected() throws {
        let session = try boot(tabs: true, size: CGSize(width: 1000, height: 500), source: keyedTableSplitSource())
        let columns = compose(ExactView(session: session), width: 1000, sidebar: false)
        let list = try node("books")
        let feed = try XCTUnwrap(session.presenter.tables.feeds[list.id])
        settle("row-0 mounted") { self.has("row-0") && feed.row(at: 0) != nil }
        let pressedNode = try node("row-0")
        let item = try XCTUnwrap(feed.selectionItem(forPress: pressedNode.id))
        XCTAssertEqual(item.key, "n:0")

        // Build the real navigation batch for pressing row-0 and inject a `renew` of row-0 into that same batch.
        let navRoot = try node("app")
        var batch = session.runtime.navigate(navRoot.id, "/big/0", now: session.now())
        batch.ops.insert(BatchOp(op: .renew, nodeID: pressedNode.id), at: 0)
        batch.splitPress = SplitPress(row: pressedNode.id, list: list.id, writesRouter: true, item: item)
        session.apply(batch)
        XCTAssertTrue(try node("route-big-0").superview === columns.detailPane)
        XCTAssertEqual(feed.table.selectedRow, 0, "item 0 stays selected when its own press batch rebinds its row")
        XCTAssertEqual(feed.selectedKey, "n:0")
    }

    /// Case 4: removing a link from an unmounted windowed section clears selection instead of shifting it to the
    /// link that takes its offset, while removing an earlier link still re-selects the surviving link on remount.
    func testRemovingLinkFromUnmountedWindowedSectionDoesNotTransferSelection() throws {
        let sections = (0..<200).map(String.init).joined(separator: ", ")
        let source = """
        routes nav
          library "/"
            book "/book/:id"

        component App
          state dropA = false
          action follow(url: string)
            nav = go(nav, url)
          action back
            nav = back(nav)
          action removeA
            dropA = true
          action restoreA
            dropA = false
          view
            main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow testId="app" width="100%" height="100%" display="flex" flex-direction="column"
              for e in stack(nav) key=e.id
                if e.name == "library"
                  column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column" testId="route-library"
                    header display="flex"
                      text "Sections" role="heading" aria-level=1 flex=1
                      button press=removeA testId="remove-a"
                        text "Remove A"
                      button press=restoreA testId="restore-a"
                        text "Restore A"
                    list virtualized=true estimated-item-height=96 flex=1 min-height=0 testId="books"
                      for s in [\(sections)] key=`s${s}`
                        section
                          header
                            text `Section ${s}` height=24
                          if s > 0 || !dropA
                            link href=`/book/${s}-a` height=32 testId=`row-${s}-a`
                              text `Link ${s}-a`
                          link href=`/book/${s}-b` height=32 testId=`row-${s}-b`
                            text `Link ${s}-b`
                if e.name == "book"
                  column navigationKey=`${e.id}` position="absolute" inset=0 testId=`route-book-${e.params.id}`
                    text `Book ${e.params.id}`
        """
        let session = try boot(tabs: false, size: CGSize(width: 1000, height: 500), source: source)
        let columns = compose(ExactView(session: session), width: 1000, sidebar: false)
        let list = try node("books")
        let feed = try XCTUnwrap(session.presenter.tables.feeds[list.id])
        settle("windowed sections mounted") { feed.windowedSections != nil && self.has("row-0-a") && feed.row(at: 1) != nil }

        // Select link 0-a (row 1 = offset 1 in section s0).
        XCTAssertTrue(feed.pressRow(1))
        XCTAssertTrue(try node("route-book-0-a").superview === columns.detailPane)
        XCTAssertEqual(feed.table.selectedRow, 1)
        XCTAssertEqual(feed.selectedKey, "s:s0")

        // Scroll to the end so s0 is unmounted.
        window?.makeFirstResponder(nil)
        let scroll = try XCTUnwrap(list.scroll), clip = scroll.contentView
        let endY = (scroll.documentView?.frame.height ?? 0) - clip.bounds.height
        clip.scroll(to: NSPoint(x: 0, y: endY))
        scroll.reflectScrolledClipView(clip)
        settle("s0 unmounted") { !self.has("row-0-a") && !self.has("row-0-b") }
        XCTAssertEqual(feed.table.selectedRow, 1, "unchanged unmounted section keeps selection at row 1")

        // Remove link 0-a from unmounted s0: link 0-b now occupies offset 1, and must NOT inherit selection.
        session.presenter.press(try node("remove-a").id)
        XCTAssertEqual(feed.table.selectedRow, -1, "removing a link from an unmounted section must not pass selection to link 0-b")

        // Scroll back to top so s0 remounts with only [header, link 0-b]: selection stays cleared.
        clip.scroll(to: .zero)
        scroll.reflectScrolledClipView(clip)
        settle("s0 remounted without 0-a") { self.has("row-0-b") && !self.has("row-0-a") }
        XCTAssertEqual(feed.table.selectedRow, -1, "scrolling back to s0 does not select link 0-b")
        XCTAssertNil(feed.selectedKey)

        // Restore 0-a, select link 0-b (row 2), unmount s0, remove 0-a, then remount s0: link 0-b re-selects at row 1.
        session.presenter.press(try node("restore-a").id)
        settle("0-a restored") { self.has("row-0-a") && self.has("row-0-b") && feed.row(at: 2) != nil }
        XCTAssertTrue(feed.pressRow(2))
        XCTAssertTrue(try node("route-book-0-b").superview === columns.detailPane)
        XCTAssertEqual(feed.table.selectedRow, 2)
        window?.makeFirstResponder(nil)
        clip.scroll(to: NSPoint(x: 0, y: endY))
        scroll.reflectScrolledClipView(clip)
        settle("s0 unmounted for 0-b") { !self.has("row-0-a") && !self.has("row-0-b") }
        session.presenter.press(try node("remove-a").id)
        XCTAssertEqual(feed.table.selectedRow, -1, "unmounted section size change clears tentative offset selection")
        clip.scroll(to: .zero)
        scroll.reflectScrolledClipView(clip)
        settle("s0 remounted with 0-b at row 1") { self.has("row-0-b") && !self.has("row-0-a") }
        XCTAssertEqual(feed.table.selectedRow, 1, "surviving link 0-b re-selects at its new offset when s0 remounts")
        XCTAssertEqual(feed.selectedKey, "s:s0")
    }
}
#endif
