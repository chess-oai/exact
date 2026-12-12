// @ref LLP 1127 D14, D19 — a `navigationPresentation="modal" navigationInspector=true` route projects into AppKit's
// trailing inspector column on macOS (non-modal, keeping list and detail live, and taking precedence over an inline
// `<aside>` inspector), and a tabbed stack's root route admits a literal `navigationSplit="<width>"`.
#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

final class SplitInspectorMacTests: XCTestCase {
    private var window: NSWindow?
    private var session: ExactSession?
    override func tearDown() {
        window?.close(); window = nil
        session?.destroy(); session = nil
    }

    private func boot(_ source: String, sidebar: Bool, autosaveName: String? = nil, size: CGSize = CGSize(width: 1200, height: 600)) throws -> (ExactSession, ExactSidebarController) {
        _ = NSApplication.shared
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let contract = dir.appendingPathComponent("app.contract"), plan = dir.appendingPathComponent("app.plan")
        try source.write(to: contract, atomically: true, encoding: .utf8)
        let compiler = Process(), said = Pipe()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", contract.path, "-o", plan.path]
        compiler.standardError = said
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0, String(decoding: said.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self))
        let session = ExactApp.shared.makeSession(label: "split-inspector-" + UUID().uuidString)
        self.session = session
        XCTAssertNil(session.boot(plan: try Data(contentsOf: plan), size: size).error)
        let view = ExactView(session: session)
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size),
                              styleMask: [.titled, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        self.window = window
        window.contentView = NSView(frame: NSRect(origin: .zero, size: size))
        let split = ExactSidebarController(view: view, autosaveName: autosaveName, minimumPageWidth: 320, sidebar: sidebar)
        split.install(in: window)
        window.setContentSize(size)
        window.layoutIfNeeded()
        return (session, split)
    }

    private func node(_ testId: String) throws -> NodeView {
        try XCTUnwrap(session?.presenter.views.values.first { $0.props["testId"] == testId }, testId)
    }

    private func settle(_ what: String, until done: () -> Bool) {
        guard let session else { return XCTFail("\(what): no session") }
        waitFor(what) { session.presenter.settlePump(); session.drainFill(); return done() }
    }

    /// A tabbed stack with a literal `navigationSplit="380"` projects a `navigationInspector=true` modal route into
    /// AppKit's trailing inspector column without opening a sheet, keeping list and detail live, and dismissing via
    /// `toggleInspector`.
    func testInspectorModalRouteProjectsIntoMacInspectorColumn() throws {
        let source = """
        routes nav
          tab library "/"
            book "/book/:id"
            info "/info"
          tab stats "/stats"
        component App
          action pick(name: string)
            nav = select(nav, name)
          action follow(url: string)
            nav = go(nav, url)
          action back
            nav = back(nav)
          action openInfo
            nav = push(nav, "/info")
          view
            main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%" display="flex" flex-direction="column"
              column flex=1 min-height=0 position="relative"
                for t in nav.tabs key=t.name
                  column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
                    for e in t.stack key=e.id
                      if e.name == "library"
                        column navigationKey=`${e.id}` navigationSplit="380" position="absolute" inset=0 display="flex" flex-direction="column" testId="route-library"
                          list flex=1 min-height=0
                            link href=path("book", "a") testId="row-a"
                              text "Book A"
                      if e.name == "book"
                        column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column" testId="route-book"
                          button press=openInfo testId="open-info"
                            text "Info"
                      if e.name == "info"
                        column navigationKey=`${e.id}` navigationPresentation="modal" navigationInspector=true position="absolute" inset=0 display="flex" flex-direction="column" testId="route-info"
                          button id="back" press=back testId="close-info"
                            text "Close"
                          text "Inspector content"
                      if e.name == "stats"
                        column navigationKey=`${e.id}` position="absolute" inset=0 testId="route-stats"
                          text "Stats"
              row role="tablist" testId="tabs" aria-label="Places"
                button role="tab" aria-controls="panel-library" aria-selected=(nav.tab == "library") press=pick("library") flex=1
                  text "Library"
                button role="tab" aria-controls="panel-stats" aria-selected=(nav.tab == "stats") press=pick("stats") flex=1
                  text "Stats"
        """
        let (session, split) = try boot(source, sidebar: true)
        settle("tab split opens at 380") { session.presenter.navigationHost.split.active }
        XCTAssertEqual(split.listColumnWidth, 380, accuracy: 1, "tab root route honors literal navigationSplit width")
        // Open book detail, then inspector route
        session.presenter.press(try node("row-a").id)
        settle("book opens in detail") { session.presenter.views.values.contains { $0.props["testId"] == "route-book" } }
        session.presenter.press(try node("open-info").id)
        settle("inspector route projects into inspector column") { split.inspectorNode?.props["testId"] == "route-info" }
        let library = try node("route-library"), book = try node("route-book"), info = try node("route-info")
        XCTAssertTrue(split.inspectorNode === info)
        XCTAssertNotNil(split.inspectorItem)
        XCTAssertFalse(try XCTUnwrap(split.inspectorItem).isCollapsed)
        XCTAssertFalse(session.presenter.dialogs.routeActive, "no AppKit modal sheet opens for navigationInspector=true")
        XCTAssertNil(session.presenter.navigationHost.paintedModal)
        XCTAssertFalse(library.isHidden); XCTAssertFalse(library.routeInert, "list stays live beside the inspector")
        XCTAssertFalse(book.isHidden); XCTAssertFalse(book.routeInert, "detail stays live beside the inspector")
        XCTAssertFalse(info.isHidden); XCTAssertFalse(info.routeInert)
        XCTAssertGreaterThan(info.frame.width, 200)
        // Toggling the inspector pops the inspector route instead of hiding a stale column
        split.toggleInspector(nil)
        settle("inspector route dismissed") { split.inspectorItem == nil && !session.presenter.views.values.contains { $0.props["testId"] == "route-info" } }
        XCTAssertFalse(book.isHidden); XCTAssertFalse(book.routeInert)
    }

    /// Beside the inspector's column the window's Back goes from the inspector's route past it and the detail's pushed
    /// route, to the route beneath, as iOS's Back there goes (the inspector, LLP 1127 §7), and is refused while the
    /// inspector's route's own Back control is disabled.
    func testBackBesideTheInspectorGoesBackPastBoth() throws {
        let source = """
        routes nav
          library "/"
            book "/book/:id"
            notes "/notes"
            info "/info"
        component App
          action follow(url: string)
            nav = go(nav, url)
          action back
            nav = back(nav)
          action openNotes
            nav = push(nav, "/notes")
          action openInfo
            nav = push(nav, "/info")
          view
            main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
              for e in stack(nav) key=e.id
                if e.name == "library"
                  column navigationKey=`${e.id}` navigationSplit="split" position="absolute" inset=0 display="flex" flex-direction="column" testId="route-library"
                    list flex=1 min-height=0
                      link href=path("book", "a") testId="row-a"
                        text "Book A"
                if e.name == "book"
                  column navigationKey=`${e.id}` position="absolute" inset=0 testId="route-book"
                    button press=openNotes testId="open-notes"
                      text "Notes"
                if e.name == "notes"
                  column navigationKey=`${e.id}` position="absolute" inset=0 testId="route-notes"
                    button press=openInfo testId="open-info"
                      text "Info"
                if e.name == "info"
                  column navigationKey=`${e.id}` navigationPresentation="modal" navigationInspector=true position="absolute" inset=0 testId="route-info"
                    button id="back" press=back testId="close-info"
                      text "Close"
        """
        let (session, split) = try boot(source, sidebar: true)
        let navigation = session.presenter.navigationHost
        let shows = { (testId: String) in session.presenter.views.values.contains { $0.props["testId"] == testId } }
        settle("the split shows") { navigation.split.active }
        session.presenter.press(try node("row-a").id)
        settle("the book is in the detail") { shows("route-book") }
        session.presenter.press(try node("open-notes").id)
        settle("the notes are pushed in the detail") { navigation.windowRoute?.pushed == true }
        session.presenter.press(try node("open-info").id)
        settle("Info is in the inspector's column") { split.inspectorNode?.props["testId"] == "route-info" }
        let close = try node("close-info")
        session.presenter.apply(wireBatch([["op": "props", "id": Int(close.id), "set": ["disabled": "true"]]]))
        XCTAssertFalse(navigation.canGoBack, "refused while Info's own Back control is disabled")
        XCTAssertFalse(navigation.goBack())
        session.presenter.apply(wireBatch([["op": "props", "id": Int(close.id), "set": [:], "clear": ["disabled"]]]))
        XCTAssertTrue(navigation.canGoBack, "the window's Back goes beside the inspector")
        XCTAssertTrue(navigation.goBack())
        settle("past Info and the notes, to the book") {
            split.inspectorItem == nil && !shows("route-info") && !shows("route-notes") && shows("route-book")
        }
    }

    /// Beside the inspector's column, Back is disabled (`canGoBack == false`) when the visit beneath
    /// the window's pushed route has no router location (a hand-keyed stack), instead of offering Back
    /// and silently returning false from `goBack()`.
    func testBackBesideTheInspectorIsDisabledWhenDestinationHasNoRouterLocation() throws {
        let source = """
        routes nav
          library "/"
            book "/book/:id"
            notes "/notes"
            info "/info"
        component App
          action follow(url: string)
            nav = go(nav, url)
          action back
            nav = back(nav)
          action openNotes
            nav = push(nav, "/notes")
          action openInfo
            nav = push(nav, "/info")
          view
            main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
              for e in stack(nav) key=e.id
                if e.name == "library"
                  column navigationKey=`${e.id}` navigationSplit="split" position="absolute" inset=0 display="flex" flex-direction="column" testId="route-library"
                    list flex=1 min-height=0
                      link href=path("book", "a") testId="row-a"
                        text "Book A"
                if e.name == "book"
                  column navigationKey=`${e.id}` position="absolute" inset=0 testId="route-book"
                    button press=openNotes testId="open-notes"
                      text "Notes"
                if e.name == "notes"
                  column navigationKey=`${e.id}` position="absolute" inset=0 testId="route-notes"
                    button press=openInfo testId="open-info"
                      text "Info"
                if e.name == "info"
                  column navigationKey=`${e.id}` navigationPresentation="modal" navigationInspector=true position="absolute" inset=0 testId="route-info"
                    button id="back" press=back testId="close-info"
                      text "Close"
        """
        let (session, split) = try boot(source, sidebar: true)
        let navigation = session.presenter.navigationHost
        let shows = { (testId: String) in session.presenter.views.values.contains { $0.props["testId"] == testId } }
        settle("the split shows") { navigation.split.active }
        session.presenter.press(try node("row-a").id)
        settle("the book is in the detail") { shows("route-book") }
        session.presenter.press(try node("open-notes").id)
        settle("the notes are pushed in the detail") { navigation.windowRoute?.pushed == true }
        session.presenter.press(try node("open-info").id)
        settle("Info is in the inspector's column") { split.inspectorNode?.props["testId"] == "route-info" }
        XCTAssertTrue(navigation.canGoBack)

        let book = try node("route-book")
        let routerKey = try XCTUnwrap(book.props["navigationKey"])
        session.presenter.apply(wireBatch([["op": "props", "id": Int(book.id), "set": ["navigationKey": "hand-keyed-book"]]]))
        XCTAssertFalse(navigation.canGoBack, "Back is disabled when the destination beneath has no router location")
        XCTAssertFalse(navigation.goBack())
        XCTAssertTrue(navigation.backObservation is NSNull)

        session.presenter.apply(wireBatch([["op": "props", "id": Int(book.id), "set": ["navigationKey": routerKey]]]))
        XCTAssertTrue(navigation.canGoBack, "Back returns once the destination has a router location")
        XCTAssertTrue(navigation.goBack())
        settle("past Info and the notes, to the book") {
            split.inspectorItem == nil && !shows("route-info") && !shows("route-notes") && shows("route-book")
        }
    }

    /// A `navigationInspector=true` modal route takes precedence over an inline `<aside>` inspector (expanding even if
    /// the inline aside was collapsed) and restores the inline aside and its collapsed state on dismissal.
    func testInspectorRouteTakesPrecedenceOverInlineAsideAndRestoresIt() throws {
        let source = """
        routes nav
          home "/"
            info "/info"
        component App
          action openInfo
            nav = push(nav, "/info")
          action back
            nav = back(nav)
          view
            main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%" display="flex" flex-direction="column"
              for e in stack(nav) key=e.id
                if e.name == "home"
                  row navigationKey=`${e.id}` position="absolute" inset=0 display="flex" testId="route-home"
                    column flex=1
                      button press=openInfo testId="open-info"
                        text "Open Inspector"
                    aside width=220 testId="inline-aside"
                      text "Inline Aside"
                if e.name == "info"
                  column navigationKey=`${e.id}` navigationPresentation="modal" navigationInspector=true position="absolute" inset=0 testId="route-info"
                    button id="back" press=back testId="close-info"
                      text "Close"
                    text "Modal Inspector"
        """
        let (session, split) = try boot(source, sidebar: false)
        settle("inline aside mounts in inspector") { split.inspectorNode?.props["testId"] == "inline-aside" }
        split.toggleInspector(nil)
        XCTAssertTrue(try XCTUnwrap(split.inspectorItem).isCollapsed, "inline aside collapses via toggleInspector")
        // Push modal inspector route: takes over and expands
        session.presenter.press(try node("open-info").id)
        settle("modal inspector replaces aside") { split.inspectorNode?.props["testId"] == "route-info" }
        XCTAssertFalse(try XCTUnwrap(split.inspectorItem).isCollapsed, "route-driven inspector opens expanded")
        let home = try node("route-home")
        XCTAssertFalse(home.isHidden); XCTAssertFalse(home.routeInert, "page beneath stays live beside inspector")
        // Dismiss modal inspector route: inline aside returns collapsed as the user left it
        split.toggleInspector(nil)
        settle("inline aside returns") { split.inspectorNode?.props["testId"] == "inline-aside" }
        XCTAssertTrue(try XCTUnwrap(split.inspectorItem).isCollapsed, "inline aside restores its collapsed preference")
    }

    /// Collapsing an aside inspector by dragging its divider records `inspectorHidden`,
    /// so it stays collapsed after a modal inspector route leaves and on the next launch.
    func testInspectorCollapsedByDividerStaysHiddenAcrossRouteAndRelaunch() throws {
        let autosave = "exact-inspector-divider-" + UUID().uuidString
        let hiddenKey = "Exact Inspector Hidden " + autosave
        let widthKey = "Exact Inspector Width " + autosave
        defer {
            UserDefaults.standard.removeObject(forKey: hiddenKey)
            UserDefaults.standard.removeObject(forKey: widthKey)
            UserDefaults.standard.removeObject(forKey: "NSSplitView Subview Frames " + autosave)
        }
        let source = """
        routes nav
          library "/"
            book "/book/:id"
            info "/info"
        component App
          action follow(url: string)
            nav = go(nav, url)
          action openInfo
            nav = push(nav, "/info")
          action back
            nav = back(nav)
          view
            main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%" display="flex" flex-direction="column"
              for e in stack(nav) key=e.id
                if e.name == "library"
                  column navigationKey=`${e.id}` navigationSplit="split" position="absolute" inset=0 display="flex" flex-direction="column" testId="route-library"
                    list flex=1 min-height=0
                      link href=path("book", "a") testId="row-a"
                        text "Book A"
                if e.name == "book"
                  row navigationKey=`${e.id}` position="absolute" inset=0 display="flex" testId="route-book"
                    column flex=1
                      button press=openInfo testId="open-info"
                        text "Open Inspector"
                    aside width=220 testId="inline-aside"
                      text "Inline Aside"
                if e.name == "info"
                  column navigationKey=`${e.id}` navigationPresentation="modal" navigationInspector=true position="absolute" inset=0 testId="route-info"
                    button id="back" press=back testId="close-info"
                      text "Close"
                    text "Modal Inspector"
        """
        let (session, split) = try boot(source, sidebar: false, autosaveName: autosave)
        settle("split opens") { session.presenter.navigationHost.split.active }
        session.presenter.press(try node("row-a").id)
        settle("inline aside mounts in inspector") { split.inspectorNode?.props["testId"] == "inline-aside" }
        let item = try XCTUnwrap(split.inspectorItem)
        XCTAssertFalse(item.isCollapsed)
        // Collapse the inspector through the split divider rather than `toggleInspector`.
        let divider = try XCTUnwrap(split.splitViewItems.indices.dropLast().last { !split.splitViewItems[$0].isCollapsed })
        split.splitView.setPosition(split.splitView.bounds.maxX, ofDividerAt: divider)
        split.splitView.layoutSubtreeIfNeeded()
        XCTAssertTrue(item.isCollapsed, "divider collapse hides the inspector")
        XCTAssertTrue(UserDefaults.standard.bool(forKey: hiddenKey), "divider collapse persists inspectorHidden")

        // Push a modal inspector route (opens expanded), then dismiss it: aside returns collapsed.
        session.presenter.press(try node("open-info").id)
        settle("modal inspector replaces aside") { split.inspectorNode?.props["testId"] == "route-info" }
        XCTAssertFalse(item.isCollapsed)
        split.toggleInspector(nil)
        settle("inline aside returns") { split.inspectorNode?.props["testId"] == "inline-aside" }
        XCTAssertTrue(item.isCollapsed, "aside returns collapsed after modal inspector dismisses")

        // A fresh controller using the same autosave starts collapsed too.
        split.release()
        let relaunched = ExactSidebarController(view: split.exactView, autosaveName: autosave, minimumPageWidth: 320, sidebar: false)
        relaunched.install(in: try XCTUnwrap(window))
        window?.layoutIfNeeded()
        settle("relaunched aside stays collapsed") { relaunched.inspectorNode?.props["testId"] == "inline-aside" }
        let relaunchedItem = try XCTUnwrap(relaunched.inspectorItem)
        XCTAssertTrue(relaunchedItem.isCollapsed, "relaunched inspector stays collapsed")
        // Uncollapsing through AppKit clears `inspectorHidden` again.
        relaunchedItem.isCollapsed = false
        relaunched.splitView.layoutSubtreeIfNeeded()
        XCTAssertFalse(UserDefaults.standard.bool(forKey: hiddenKey), "expanding clears persisted inspectorHidden")
        relaunched.release()
    }
}
#endif
