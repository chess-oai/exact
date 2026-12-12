import QuartzCore
import XCTest
import ExactCore
@testable import ExactKit
@testable import ExactSticky
@testable import ExactAnimations
@testable import ExactSvg
@testable import ExactSurfaces
@testable import ExactControls
@testable import ExactNavigation
@testable import ExactCollections
@testable import ExactEffects
#if os(macOS)
import AppKit
#else
import UIKit
@testable import ExactDialogs
#if os(iOS)
@testable import ExactGroupedLists
@testable import ExactTextSelection
#endif
#endif

/// Presenter.reset() across a session restart drops every ViewId-keyed and
/// per-document state container across `Presenter` and its hosts so the
/// restarted runtime's fresh ViewIds inherit no prior-document state.
final class PresenterResetTests: XCTestCase {
    override class func setUp() {
        super.setUp()
        ExactSticky.install()
        ExactAnimations.install()
        ExactSvg.install()
        ExactSurfaces.install()
        ExactControls.install()
        ExactNavigation.install()
        ExactCollections.install()
        ExactEffects.install()
        #if os(iOS) || os(tvOS)
        ExactDialogs.install()
        #if os(iOS)
        ExactGroupedLists.install()
        ExactTextSelection.install()
        #endif
        #endif
    }

    private func viewLayer(_ view: NodeView?) -> CALayer? { view?.layer }

    private func logCount(_ session: ExactSession, containing needle: String) -> Int {
        session.agent(#"{"op":"logs","since":0}"#).components(separatedBy: needle).count - 1
    }

    private func bootedSession(_ label: String, size: CGSize) throws -> ExactSession {
        let session = ExactApp.shared.makeSession(label: label)
        XCTAssertNil(session.boot(plan: try fixturePlan("FIELDLESS"), size: size).error)
        session.presenter.reset()
        return session
    }

    func testResetDropsStickyAnimationSvgCanvasAndTableState() throws {
        let p = Presenter()
        #if os(macOS)
        p.viewport.frame = NSRect(x: 0, y: 0, width: 300, height: 200)
        #else
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 200)
        #endif
        let shape: [String: Any] = [
            "id": 1, "n": 7, "h": 1, "o": 1,
            "p": [0, 10, 5, 1, 110, 5, 1, 110, 55, 1, 10, 55, 3],
            "f": [239, 68, 68, 255], "w": 12, "ml": 4,
        ]
        let animSpec: [String: Any] = [
            "id": "slide#0#transform.translation.x", "k": "transform.translation.x",
            "s": 0.0, "dl": 0.0, "d": 1.0, "n": 1.0,
            "t": [0.0, 1.0], "v": [0.0, 40.0], "c": [Any](), "fill": 3,
        ]
        let canvasOp = { (lifetime: Int) -> [String: Any] in
            ["op": "canvas2d", "id": 5, "lifetime": lifetime, "generation": 0, "seq": 0, "fresh": true,
             "w": 40, "h": 40, "scale": 1.0, "stretch": false, "lists": [String]()]
        }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "svg"],
            ["op": "create", "id": 5, "kind": "canvas2d"],
            ["op": "create", "id": 6, "kind": "view", "props": ["semanticTag": "table"]],
            ["op": "create", "id": 7, "kind": "view", "props": ["semanticTag": "th"]],
            ["op": "children", "id": 6, "ids": [7]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ["op": "content", "id": 1, "w": 200.0, "h": 500.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 20.0, "w": 50.0, "h": 50.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 50.0, "h": 50.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 120.0, "h": 60.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 40.0, "h": 40.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 100.0, "h": 40.0],
            ["op": "sticky", "id": 2, "scroller": 1, "natural": [0, 20, 50, 70],
             "limit": [0, 0, 200, 500], "port": [0, 0, 200, 100], "insets": [0, NSNull(), NSNull(), NSNull()]],
            ["op": "animations", "id": 3, "specs": [animSpec]],
            ["op": "svg", "id": 4, "scene": ["box": [0, 0, 120, 60], "t": [1, 0, 0, 1, 0, 0], "els": [shape]]],
            canvasOp(1),
            ["op": "table", "id": 6, "size": [1, 1]],
            ["op": "table", "id": 7, "table": 6, "place": [0, 1, 0, 1]],
        ]))
        p.canvas2d.waitForReplays()

        let stickyHost = try XCTUnwrap(p.stickies as? StickyHost)
        let oldAnimatedLayer = viewLayer(p.views[3])
        let oldCanvasLayer = try XCTUnwrap(viewLayer(p.views[5])?.sublayers?.first { $0.contents != nil })
        let oldTable = try XCTUnwrap(p.views[6])
        XCTAssertFalse(stickyHost.isEmpty)
        XCTAssertTrue(p.boxAnimations.tracks(3))
        XCTAssertTrue(p.boxAnimations.playsTransform(3, flying: false, clock: nil))
        XCTAssertEqual(p.svg?.target(4, at: CGPoint(x: 60, y: 30)), 7)
        XCTAssertNotNil(p.tableGrid.sizes[6])
        XCTAssertNotNil(p.tableGrid.places[7])
        #if os(macOS)
        _ = oldTable.accessibilityColumns()
        _ = oldTable.accessibilityHeader()
        XCTAssertNotNil(p.tableGrid.columns[6])
        XCTAssertNotNil(p.tableGrid.headers[6])
        #else
        _ = oldTable
        #endif

        p.reset()

        XCTAssertTrue(stickyHost.isEmpty)
        XCTAssertFalse(p.boxAnimations.tracks(3))
        XCTAssertFalse(p.boxAnimations.playsTransform(3, flying: false, clock: nil))
        XCTAssertTrue(oldAnimatedLayer?.animationKeys()?.isEmpty ?? true)
        XCTAssertNil(p.svg?.target(4, at: CGPoint(x: 60, y: 30)))
        XCTAssertNil(oldCanvasLayer.superlayer)
        XCTAssertTrue(p.tableGrid.sizes.isEmpty)
        XCTAssertTrue(p.tableGrid.places.isEmpty)
        #if os(macOS)
        XCTAssertTrue(p.tableGrid.columns.isEmpty)
        XCTAssertTrue(p.tableGrid.headers.isEmpty)
        #endif

        // A fresh tree reusing the same ViewIds inherits none of the prior tree's state.
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "create", "id": 5, "kind": "canvas2d"],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ["op": "content", "id": 1, "w": 200.0, "h": 500.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 20.0, "w": 50.0, "h": 50.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 50.0, "h": 50.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 120.0, "h": 60.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 40.0, "h": 40.0],
            canvasOp(1),
        ]))
        p.canvas2d.waitForReplays()
        let freshView2 = try XCTUnwrap(p.views[2])
        p.stickies.scrolled(1)
        p.stickies.regridded(2)
        XCTAssertEqual(freshView2.stickyOffset, .zero)
        XCTAssertFalse(p.boxAnimations.playsTransform(3, flying: false, clock: nil))
        XCTAssertNil(p.svg?.target(4, at: CGPoint(x: 60, y: 30)))
        let freshCanvasLayer = try XCTUnwrap(viewLayer(p.views[5])?.sublayers?.first { $0.contents != nil })
        XCTAssertFalse(freshCanvasLayer === oldCanvasLayer)
    }

    #if os(macOS)
    func testMacResetReleasesBlockHostShownAndPreventsTextSelectionCollisions() throws {
        let p = Presenter()
        p.viewport.frame = NSRect(x: 0, y: 0, width: 320, height: 200)
        p.blocks.samplesOwners = true
        var usedSizes: [(UInt32, CGSize)] = []
        p.blocks.onUsed = { usedSizes.append(($0, $1)) }

        weak var oldDetail: NodeView?
        weak var oldParagraph: NodeView?
        try autoreleasepool {
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view"],
                ["op": "create", "id": 10, "kind": "view"],
                ["op": "create", "id": 11, "kind": "text", "props": ["text": "Old detail text"], "style": ["user_select": "text"]],
                ["op": "children", "id": 10, "ids": [11]],
                ["op": "children", "id": 1, "ids": [10]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 200.0],
                ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
                ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 180.0, "h": 24.0],
            ]))
            let detail = try XCTUnwrap(p.views[10])
            let paragraph = try XCTUnwrap(p.views[11])
            oldDetail = detail
            oldParagraph = paragraph

            let pane = BlockView(frame: NSRect(x: 0, y: 0, width: 200, height: 100))
            p.blocks.show(detail, in: pane, block: .size(pane.bounds.size))
            p.apply(wireBatch([
                ["op": "block", "id": 10, "w": 200.0, "h": 100.0, "rect": [0.0, 0.0, 200.0, 100.0]],
            ]))
            XCTAssertEqual(p.blocks.shown.map(\.id), [10])
            XCTAssertTrue(p.blocks.hasEntry(10))
            XCTAssertEqual(usedSizes.count, 1)

            // Simulate SplitHost.reset() detaching the held view from the pane before Presenter.reset().
            detail.removeFromSuperview()
            p.reset()
        }

        XCTAssertTrue(p.blocks.shown.isEmpty, "BlockHost.shown must not retain views across reset")
        XCTAssertFalse(p.blocks.hasEntry(10), "BlockHost must clear entries, used, rects, margined, and owner updates on reset")
        XCTAssertTrue(p.blocks.toldUpdates.isEmpty)
        XCTAssertTrue(p.blocks.pending.isEmpty)
        XCTAssertNil(oldDetail, "old block root must deallocate after reset")
        XCTAssertNil(oldParagraph, "old block subtree must deallocate after reset")

        // A fresh document reusing IDs 10 and 11 sees only the new paragraphs and fires onUsed again.
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "text", "props": ["text": "Fresh text"], "style": ["user_select": "text"]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 200.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 180.0, "h": 24.0],
        ]))
        let freshDetail = try XCTUnwrap(p.views[10])
        let freshParagraph = try XCTUnwrap(p.views[11])
        XCTAssertEqual(p.selection.shownParagraphs.map(\.id), [11])
        XCTAssertTrue(p.selection.shownParagraphs.first === freshParagraph)
        XCTAssertEqual(p.selection.paragraphs.map(\.id), [11])
        XCTAssertTrue(p.selection.paragraphs.first === freshParagraph)

        let freshPane = BlockView(frame: NSRect(x: 0, y: 0, width: 200, height: 100))
        p.blocks.show(freshDetail, in: freshPane, block: .size(freshPane.bounds.size))
        p.apply(wireBatch([
            ["op": "block", "id": 10, "w": 200.0, "h": 100.0, "rect": [0.0, 0.0, 200.0, 100.0]],
        ]))
        XCTAssertEqual(usedSizes.count, 2, "fresh block with same id and size must still notify onUsed after reset")
    }

    func testMacResetClearsHoverMovesAndDisplayLinks() {
        let p = Presenter()
        p.viewport.frame = NSRect(x: 0, y: 0, width: 200, height: 100)
        var delivered: [UInt32] = []
        p.onPointer = { id, _, _ in delivered.append(id) }

        let batch = wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["pointermove"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 100.0, "h": 40.0],
        ])
        p.apply(batch)

        let sample = PointerSample(x: 10, y: 10, buttons: 0, pressure: 0, type: "mouse", id: 1, clientX: 10, clientY: 10, button: -1)
        p.hoverMoved(2, sample)
        XCTAssertEqual(p.hoverMoves.count, 1)
        XCTAssertNotNil(p.hoverLink)

        p.reset()

        XCTAssertTrue(p.hoverMoves.isEmpty, "hoverMoves must clear on reset")
        XCTAssertNil(p.hoverLink, "hoverLink must be invalidated and cleared on reset")
        XCTAssertNil(p.followLink, "followLink must be invalidated and cleared on reset")

        // Mounting a new node with the same id and flushing must deliver nothing from before reset.
        p.apply(batch)
        p.flushHoverMove()
        XCTAssertTrue(delivered.isEmpty, "stale hover move must not reach a restarted node with the same id")
    }

    func testMacResetClearsSegmentDecisionsAndReports() throws {
        let session = try bootedSession("reset-segments-mac", size: CGSize(width: 300, height: 100))
        defer { session.destroy() }
        let p = session.presenter
        p.viewport.frame = NSRect(x: 0, y: 0, width: 300, height: 100)

        let tablistBatch = wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["accessibilityRole": "tablist"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["accessibilityRole": "tab", "accessibilityLabel": "One"], "handlers": ["press"]],
            ["op": "create", "id": 4, "kind": "view", "props": ["accessibilityRole": "tab", "accessibilityLabel": "Two"], "handlers": ["press"]],
            ["op": "children", "id": 2, "ids": [3, 4]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 100.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 80.0, "h": 30.0],
            ["op": "frame", "id": 4, "x": 80.0, "y": 0.0, "w": 80.0, "h": 30.0],
        ], segments: [segmented(2, [3, 4])])
        let needle = "tablist #2: projected to NSSegmentedControl (2 segments)"
        p.apply(tablistBatch)
        XCTAssertEqual(logCount(session, containing: needle), 1)

        p.reset()

        p.apply(tablistBatch)
        XCTAssertEqual(logCount(session, containing: needle), 2, "SegmentHost.decisions must clear on reset so restarted tablists journal again")
    }

    func testMacResetClearsScrollportBarsAndShortcutsAndSubsystems() throws {
        let session = ExactApp.shared.makeSession(label: "reset-mac-subsystems")
        defer { session.destroy() }
        let p = session.presenter
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        defer { window.close() }

        let fileMenu = ShortcutMenu(title: "File")
        p.shortcuts.attach(fileMenu)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "button",
             "props": ["accessibilityLabel": "Save", "accessibilityKeyShortcuts": "Meta+s", "menuPlacement": "file"],
             "handlers": ["press"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 500.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 50.0, "w": 80.0, "h": 30.0],
        ]))
        ScrollportBars.set([2], in: p)
        p.tables.setSplitList(1)
        p.pendingTips.insert(3)
        p.regionsUntold[2] = (nil, nil)
        XCTAssertTrue(ScrollportBars.states.object(forKey: p)?.bars.contains(2) == true)
        XCTAssertTrue(fileMenu.items.contains { $0.title == "Save" })

        p.reset()

        XCTAssertTrue(ScrollportBars.states.object(forKey: p)?.bars.isEmpty ?? true, "ScrollportBars must clear on macOS reset")
        XCTAssertFalse(fileMenu.items.contains { $0.title == "Save" }, "ShortcutHost.reset() must remove added menu items")
        XCTAssertTrue(p.pendingTips.isEmpty)
        XCTAssertTrue(p.regionsUntold.isEmpty)
    }
    #endif

    #if os(iOS) || os(tvOS)
    func testIOSResetClearsModalRefusedRoute() throws {
        let session = try bootedSession("reset-modal-refusal", size: CGSize(width: 320, height: 500))
        defer { session.destroy() }
        let p = session.presenter
        p.viewport.frame = CGRect(x: 0, y: 0, width: 320, height: 500)
        let modalHost = try XCTUnwrap(p.modals as? ModalHost)
        let orphan = UIViewController()

        let routeBatch = wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "sheet", "navigationPresentation": "modal"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 500.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 320.0, "h": 500.0],
        ])
        let needle = "modal route #2 refused: the owning controller has no window"
        p.apply(routeBatch)
        let firstRoute = try XCTUnwrap(p.views[2])
        XCTAssertFalse(modalHost.canPresent(from: orphan, route: firstRoute))
        XCTAssertEqual(logCount(session, containing: needle), 1)

        p.reset()

        p.apply(routeBatch)
        let secondRoute = try XCTUnwrap(p.views[2])
        XCTAssertFalse(modalHost.canPresent(from: orphan, route: secondRoute))
        XCTAssertEqual(logCount(session, containing: needle), 2, "ModalHost.refusedRoute must clear on reset so restarted routes log refusals again")
    }

    func testIOSResetClearsOwnersToolbarsMenusAndLooseDocumentState() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 320, height: 500)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["ariaModal": "true", "contextTarget": "src"]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Selectable paragraph"], "style": ["user_select": "text"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 500.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 100.0, "w": 200.0, "h": 30.0],
        ]))

        let node2 = try XCTUnwrap(p.views[2])
        p.announcedModal = (id: 2, incarnation: node2.incarnation)
        p.modalViews.add(node2)
        p.fieldsWaiting.insert(2)
        p.regionsUntold[2] = (nil, nil)
        p.presentedText.insert(3)
        p.changedText.insert(3)
        p.menus.given[2] = []
        p.menus.givenHeaders[2] = ["H"]
        p.menus.presentedMenu[2] = 1
        #if os(iOS)
        p.statusBarNoted.insert("refusal")
        let grouped = try XCTUnwrap(p.groupedLists as? GroupedListHost)
        grouped.reads[2] = (Data(), nil, [:])
        grouped.tellOwed = true
        let selectionHost = try XCTUnwrap(p.textSelection as? TextSelectionHost)
        _ = selectionHost.install(try XCTUnwrap(p.views[3]))
        XCTAssertFalse(selectionHost.texts.isEmpty)
        #endif

        p.reset()

        XCTAssertNil(p.announcedModal)
        XCTAssertEqual(p.modalViews.count, 0)
        XCTAssertTrue(p.fieldsWaiting.isEmpty)
        XCTAssertTrue(p.regionsUntold.isEmpty)
        XCTAssertTrue(p.presentedText.isEmpty)
        XCTAssertTrue(p.changedText.isEmpty)
        XCTAssertTrue(p.contextAnchors.isEmpty)
        XCTAssertTrue(p.gridMoved.isEmpty)
        XCTAssertTrue(p.awaitingFrame.isEmpty)
        XCTAssertTrue(p.menus.given.isEmpty)
        XCTAssertTrue(p.menus.givenHeaders.isEmpty)
        XCTAssertTrue(p.menus.presentedMenu.isEmpty)
        #if os(iOS)
        XCTAssertTrue(p.statusBarNoted.isEmpty)
        XCTAssertTrue(grouped.reads.isEmpty)
        XCTAssertFalse(grouped.tellOwed)
        XCTAssertTrue(selectionHost.texts.isEmpty)
        #endif
    }
    #endif

    /// Structural invariant: after `Presenter.reset()`, every stored property of `Presenter`
    /// is either explicitly classified as session/window-owned (callbacks, viewport/root chrome,
    /// window metrics, or persistent host controllers) OR empty/nil; and no child host on
    /// `Presenter` retains any non-empty `UInt32`-keyed or `NodeView`-referencing collection.
    func testResetLeavesNoStalePerNodeStateAcrossPresenterAndHosts() throws {
        let session = ExactApp.shared.makeSession(label: "reset-mirror-audit")
        defer { session.destroy() }
        let p = session.presenter
        #if os(macOS)
        p.viewport.frame = NSRect(x: 0, y: 0, width: 320, height: 240)
        #else
        p.viewport.frame = CGRect(x: 0, y: 0, width: 320, height: 240)
        #endif

        let shape: [String: Any] = [
            "id": 1, "n": 7, "h": 1, "o": 1,
            "p": [0, 10, 5, 1, 110, 5, 1, 110, 55, 1, 10, 55, 3],
            "f": [239, 68, 68, 255], "w": 12, "ml": 4,
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Hello"], "style": ["user_select": "text"]],
            ["op": "create", "id": 3, "kind": "svg"],
            ["op": "create", "id": 4, "kind": "view", "props": ["accessibilityRole": "tablist"]],
            ["op": "create", "id": 5, "kind": "view", "props": ["accessibilityRole": "tab", "accessibilityLabel": "A"], "handlers": ["press"]],
            ["op": "create", "id": 6, "kind": "view", "props": ["semanticTag": "table"]],
            ["op": "create", "id": 7, "kind": "view", "props": ["semanticTag": "th"]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "children", "id": 6, "ids": [7]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 6]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 240.0],
            ["op": "content", "id": 1, "w": 320.0, "h": 600.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 24.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 30.0, "w": 120.0, "h": 60.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 100.0, "w": 200.0, "h": 36.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 80.0, "h": 30.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 140.0, "w": 120.0, "h": 40.0],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 120.0, "h": 40.0],
            ["op": "sticky", "id": 2, "scroller": 1, "natural": [0, 0, 200, 24],
             "limit": [0, 0, 320, 600], "port": [0, 0, 320, 240], "insets": [0, NSNull(), NSNull(), NSNull()]],
            ["op": "svg", "id": 3, "scene": ["box": [0, 0, 120, 60], "t": [1, 0, 0, 1, 0, 0], "els": [shape]]],
            ["op": "table", "id": 6, "size": [1, 1]],
            ["op": "table", "id": 7, "table": 6, "place": [0, 1, 0, 1]],
        ]))

        // Force lazy hosts to materialize so the Mirror audit inspects every child host.
        _ = p.focusEvents
        _ = p.flightHost
        _ = p.drags
        _ = p.reorders
        _ = p.transformGeometry
        _ = p.collections
        _ = p.stickies
        _ = p.leaves
        _ = p.menus
        _ = p.dialogs
        _ = p.segments
        _ = p.controls
        _ = p.fieldSelections
        _ = p.elements
        _ = p.navigation
        _ = p.popoverEvents
        #if os(macOS)
        _ = p.blocks
        _ = p.tables
        _ = p.dataTables
        _ = p.alerts
        _ = p.inputGates
        _ = p.backSwipe
        _ = p.shortcuts
        _ = p.toolbar
        _ = p.covers
        _ = p.statusItems
        _ = p.sidebar
        _ = p.selection
        _ = p.mouseSwipe
        _ = p.mouseLayoutPan
        _ = p.mouseDrags
        _ = p.mouseDragOut
        _ = p.mouseChain
        let pane = BlockView(frame: NSRect(x: 0, y: 0, width: 120, height: 60))
        p.blocks.show(try XCTUnwrap(p.views[2]), in: pane, block: .size(pane.bounds.size))
        p.hoverMoved(5, PointerSample(x: 1, y: 1, buttons: 0, pressure: 0, type: "mouse", id: 1, clientX: 1, clientY: 1, button: -1))
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": [
            "reach": [0, 0, 0, 0], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()], "keyboard": [0, 0, 0, 0],
            "bandReaches": [true, true, true, true], "container": [true, true, true, true],
        ]]]))
        XCTAssertNotNil(p.ownerTerms.terms[1], "the audit below needs terms for the reset to clear")
        #else
        _ = p.nativeGeometry
        _ = p.pool
        _ = p.flats
        _ = p.swipeActions
        _ = p.rowCells
        _ = p.accent
        _ = p.keyboardToolbars
        _ = p.modals
        _ = p.owners
        _ = p.elementScrolls
        _ = p.scrollPump
        #if os(iOS)
        _ = p.dragOut
        _ = p.dragIn
        _ = p.groupedLists
        _ = p.textSelection
        if #available(iOS 27.1, *) { _ = p.arrangements }
        _ = (p.modals as? ModalHost)?.canPresent(from: UIViewController(), route: try XCTUnwrap(p.views[2]))
        #endif
        #endif

        p.reset()

        // Every stored property on Presenter that is intentionally owned by the session/window
        // (surviving a document reload): persistent views, window metrics, wired event closures,
        // and child host instances (which are audited recursively below).
        let sessionOwnedPresenterFields: Set<String> = [
            "session", "root", "viewport", "documentLanguage", "documentDirection",
            "launchAutofocusReleased", "orientationLock", "viewportFit", "insets", "regions", "fold",
            "devPill", "personScrolls", "inlineHoverTransition", "applying", "resetting",
            // Persistent host/subsystem containers (audited recursively below):
            "chrome", "glassGroups", "drags", "reorders", "transformGeometry", "videoVisibility",
            "collections", "stickies", "tableGrid", "leaves", "textRasters", "menus", "dialogs",
            "svg", "boxAnimations", "boxFilters", "canvas2d", "segments", "controls", "fieldSelections",
            "elements", "navigation", "popoverEvents", "focusEvents", "flightHost", "anchorChanges",
            "regionMeasures",
            // Session-wired event callbacks:
            "onPress", "onClose", "onCancel", "onChange", "onIntrinsic", "onCommand", "onViewportFit",
            "onHover", "onFocus", "onBlur", "onKey", "onClipboard", "onDrop", "onDblclick",
            "onSelectionChange", "onPointer", "onSwiperight", "onRefresh", "onPan", "onPanRelease",
            "onPanSample", "panVelocity", "onScroll", "onScrollend", "onScrollDrag", "onScrolled",
            "onSubmit", "onLoad", "onMessage", "onInput", "onChecked", "onControlValue",
            "selectOptions", "buttonFace", "onCovers", "onResizeBox", "onFocusEvent",
            // Platform-specific session/window-owned fields:
            "documentMount", "fixedOverlay", "chromeDirection", "intersectHandlerCount",
            "clipboardHandlerCount", "clipboardAncestryWalks", "listRowDependencyBuilds",
            "scrollAskCount", "gradientScrolls", "nativeGeometry", "pool", "flats",
            "swipeActions", "rowCells", "accent", "dragOut", "dragIn", "keyboardToolbars",
            "groupedLists", "deferredPresses", "modals", "owners", "arrangementHost", "interactiveWidget",
            "keyboardTop", "keyboardEndFrame", "aspectFitWord", "hasFold", "hingeReported",
            "keyboardInset", "pinnedRoom", "keyboardPrompt",
            "defaultPrevented", "preventedTouches", "authoredFocus", "propagationStopped",
            "deliveringFocus", "elementScrolls", "fragmentSeen", "textSurfaceBuilds",
            "scrollSignpostIntervals", "textIndex", "scrollPump", "pressHeld", "onCanvasColor",
            "title", "onTitle", "textSelection", "statusBar", "statusBarUpdateAnimation",
            "onStatusBar", "menuKey", "focusGuides", "playPauseKey",
            // macOS session/window-owned fields:
            "dragDestinations", "scrollObserver", "blocks", "ownerTerms", "tables", "dataTables", "alerts",
            "inputGates", "backSwipe", "fieldEditor", "shortcuts", "toolbar", "titleBarRegions", "covers",
            "statusItems", "sidebar", "titlebarArea", "pumpTarget", "inScrollCallback",
            "textPending", "pumping", "pumpSchedule", "pumpScreen", "focusByPointer",
            "hoverTarget", "followTarget", "agentPointer", "onListIndex", "onListText",
            "rowReuseWatch", "hoverTransition", "drainingGeometry", "teardown", "revealedStage",
            "keyViewLoopStale", "landing",
            "selection", "mouseSwipe", "mouseLayoutPan", "mouseDrags", "mouseDragOut", "mouseChain",
        ]

        func normalize(_ label: String) -> String {
            label.hasPrefix("$__lazy_storage_$_") ? String(label.dropFirst("$__lazy_storage_$_".count)) : label
        }

        func nonEmptyViolation(_ value: Any) -> String? {
            let mirror = Mirror(reflecting: value)
            switch mirror.displayStyle {
            case .dictionary, .set, .collection:
                return mirror.children.isEmpty ? nil : "\(mirror.children.count) entries"
            case .optional:
                guard let (_, wrapped) = mirror.children.first else { return nil }
                // Skip closure callbacks (`((UInt32) -> ...)?`).
                if String(describing: type(of: wrapped)).contains("->") { return nil }
                return "non-nil (\(type(of: wrapped)))"
            default:
                if let table = value as? NSHashTable<NodeView>, table.count > 0 { return "\(table.count) objects" }
                #if os(macOS)
                if let map = value as? NSMapTable<NSView, NSView>, map.count > 0 { return "\(map.count) entries" }
                #endif
                return nil
            }
        }

        var presenterViolations: [String] = []
        var hostObjects: [(String, Any)] = []

        for child in Mirror(reflecting: p).children {
            guard let rawLabel = child.label else { continue }
            let name = normalize(rawLabel)
            // Collect materialized host objects for recursive UInt32/NodeView audit.
            let m = Mirror(reflecting: child.value)
            if m.displayStyle == .class {
                hostObjects.append((name, child.value))
            } else if m.displayStyle == .optional, let (_, wrapped) = m.children.first {
                let wm = Mirror(reflecting: wrapped)
                if wm.displayStyle == .class, !["session", "root", "viewport", "documentMount", "fixedOverlay"].contains(name) {
                    hostObjects.append((name, wrapped))
                }
            }
            if sessionOwnedPresenterFields.contains(name) { continue }
            if let reason = nonEmptyViolation(child.value) {
                presenterViolations.append("Presenter.\(name): \(reason)")
            }
        }
        XCTAssertEqual(presenterViolations, [], "Unclassified Presenter fields retained state after reset()")

        // Audit every materialized child host for surviving UInt32- or NodeView-typed collections/optionals.
        let allowedHostFields: Set<String> = [
            // Window-attached view/controller caches (not node-id state):
            "viewport.restingTint",
            "navigation.tabOwner",
            "navigation.primaryNavigation",
            // Retiring UIKit modals finish their dismissal animation asynchronously across reload:
            "modals.retiring",
            "modals.dismissing",
            // Persistent session callbacks / counters:
            "collections.lastVisited",
            "controls.presenter",
            "segments.presenter",
            "owners.presenter",
            "blocks.presenter",
            "selection.presenter",
            "textSelection.presenter",
            "menus.presenter",
            "dialogs.presenter",
            "alerts.presenter",
            "shortcuts.presenter",
            "toolbar.presenter",
            "titleBarRegions.presenter",
            "sidebar.presenter",
            "navigation.presenter",
            "modals.presenterRef",
        ]

        var hostViolations: [String] = []
        let skipHosts: Set<String> = ["session", "root", "viewport", "documentMount", "fixedOverlay", "pumpTarget", "hoverTarget", "followTarget", "fieldEditor", "scrollObserver"]

        func auditHost(_ prefix: String, _ object: Any, depth: Int) {
            guard depth < 2 else { return }
            for child in Mirror(reflecting: object).children {
                guard let rawLabel = child.label else { continue }
                let name = normalize(rawLabel)
                let path = "\(prefix).\(name)"
                if allowedHostFields.contains(path) { continue }
                let typeDesc = String(describing: type(of: child.value))
                // Inspect any UInt32- or NodeView-holding collection/optional (excluding closures and weak Presenter refs).
                let holdsPerNodeState = (typeDesc.contains("UInt32") || typeDesc.contains("NodeView")) && !typeDesc.contains("->")
                if holdsPerNodeState, let reason = nonEmptyViolation(child.value) {
                    hostViolations.append("\(path) (\(typeDesc)): \(reason)")
                }
                // Recurse one level into sub-hosts like NavigationHost.split or MenuHost.context.
                if ["split", "context", "barHosted", "painted", "focus"].contains(name) {
                    let cm = Mirror(reflecting: child.value)
                    if cm.displayStyle == .class {
                        auditHost(path, child.value, depth: depth + 1)
                    } else if cm.displayStyle == .optional, let (_, wrapped) = cm.children.first,
                              Mirror(reflecting: wrapped).displayStyle == .class {
                        auditHost(path, wrapped, depth: depth + 1)
                    }
                }
            }
        }

        for (name, object) in hostObjects where !skipHosts.contains(name) {
            auditHost(name, object, depth: 0)
        }
        XCTAssertEqual(hostViolations, [], "Child hosts retained UInt32/NodeView state after Presenter.reset()")
        #if os(iOS) || os(tvOS)
        if let vp = p.viewport as? Viewport {
            XCTAssertTrue(vp.authoredBars.isEmpty)
            XCTAssertTrue(vp.edgeBars.isEmpty)
            XCTAssertFalse(vp.edgesOwed)
            XCTAssertNil(vp.documentNode)
            XCTAssertTrue(vp.scrollportBars.isEmpty)
            XCTAssertTrue(vp.childLists.isEmpty)
        }
        #endif
    }

    func testDestroyingAContainingBlockDropsItsFixedHolders() throws {
        let p = Presenter()
        defer { p.reset() }
        #if os(macOS)
        p.viewport.frame = NSRect(x: 0, y: 0, width: 300, height: 300)
        #else
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 300)
        #endif
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "blockOwner"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "blockFixed", "fixedHost": "block:2:2"]],
            ["op": "create", "id": 4, "kind": "view", "props": ["testId": "cbOwner"]],
            ["op": "create", "id": 5, "kind": "view", "props": ["testId": "cbFixed", "fixedHost": "cb:4:4"]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "children", "id": 1, "ids": [2, 4]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 20.0, "w": 120.0, "h": 120.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 40.0, "h": 40.0],
            ["op": "frame", "id": 4, "x": 140.0, "y": 20.0, "w": 120.0, "h": 120.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 40.0, "h": 40.0],
        ]))
        let blockOwner = try XCTUnwrap(p.views[2])
        let cbOwner = try XCTUnwrap(p.views[4])
        let blockHolder = try XCTUnwrap(p.views[3]?.superview as? FixedHolder)
        let cbHolder = try XCTUnwrap(p.views[5]?.superview as? FixedHolder)
        XCTAssertTrue(p.fixedOverlay.ownsHolder(for: blockOwner))
        XCTAssertTrue(p.fixedOverlay.ownsHolder(for: cbOwner))
        XCTAssertNotNil(p.fixedOverlay.gridOrigin(above: blockHolder))
        XCTAssertNotNil(p.fixedOverlay.gridOrigin(above: cbHolder))
        XCTAssertTrue(p.fixedOverlay.inspectionOwns(blockHolder, under: blockOwner))
        XCTAssertTrue(p.fixedOverlay.inspectionOwns(cbHolder, under: cbOwner))

        p.apply(wireBatch([
            ["op": "children", "id": 1, "ids": []],
            ["op": "destroy", "id": 3], ["op": "destroy", "id": 2],
            ["op": "destroy", "id": 5], ["op": "destroy", "id": 4],
        ]))
        XCTAssertFalse(p.fixedOverlay.ownsHolder(for: blockOwner), "blockHolder must drop when its owner is destroyed")
        XCTAssertFalse(p.fixedOverlay.ownsHolder(for: cbOwner), "cbHolder must drop when its owner is destroyed")
        XCTAssertNil(p.fixedOverlay.gridOrigin(above: blockHolder))
        XCTAssertNil(p.fixedOverlay.gridOrigin(above: cbHolder))
        XCTAssertFalse(p.fixedOverlay.inspectionOwns(blockHolder, under: blockOwner))
        XCTAssertFalse(p.fixedOverlay.inspectionOwns(cbHolder, under: cbOwner))

        // Mounting a new fixed child into a fresh owner creates a fresh live holder (never a stale one).
        p.apply(wireBatch([
            ["op": "create", "id": 6, "kind": "view", "props": ["testId": "newOwner"]],
            ["op": "create", "id": 7, "kind": "view", "props": ["testId": "newFixed", "fixedHost": "block:6:6"]],
            ["op": "children", "id": 6, "ids": [7]],
            ["op": "children", "id": 1, "ids": [6]],
            ["op": "frame", "id": 6, "x": 15.0, "y": 25.0, "w": 120.0, "h": 120.0],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 40.0, "h": 40.0],
        ]))
        let newOwner = try XCTUnwrap(p.views[6])
        let newHolder = try XCTUnwrap(p.views[7]?.superview as? FixedHolder)
        XCTAssertFalse(newHolder === blockHolder)
        XCTAssertNotNil(p.fixedOverlay.gridOrigin(above: newHolder))
        XCTAssertTrue(p.fixedOverlay.inspectionOwns(newHolder, under: newOwner))
    }

    func testStateReadsKernelLayoutAndReplacementPastA309DigitSlotFloat() throws {
        let huge = "1" + String(repeating: "0", count: 308) + ".0"
        let payload = """
        {"slots":{"huge":\(huge),"nested":{"kernelLayout":{"provisionalLayouts":99},"text":"a\\"b\\\\c"}},"kernelLayout":{"provisionalLayouts":3,"maxPasses":2},"replacement":{"applied":true}}
        """
        // Confirm Foundation's JSONSerialization rejects the full payload because of the 309-digit literal.
        XCTAssertThrowsError(try JSONSerialization.jsonObject(with: Data(payload.utf8)))
        let kernelLayout = try XCTUnwrap(Agent.topLevelJSONObjectField("kernelLayout", in: payload))
        XCTAssertEqual(kernelLayout["provisionalLayouts"] as? Int, 3)
        XCTAssertEqual(kernelLayout["maxPasses"] as? Int, 2)
        let replacement = try XCTUnwrap(Agent.topLevelJSONObjectField("replacement", in: payload))
        XCTAssertEqual(replacement["applied"] as? Bool, true)

        let session = ExactApp.shared.makeSession(label: "huge-float-state")
        defer { session.destroy() }
        let sections = Agent(session: session).stateSections(runnerState: payload)
        let layout = try XCTUnwrap(sections["layout"] as? [String: Any])
        XCTAssertEqual(layout["provisionalLayouts"] as? Int, 3)
        XCTAssertEqual(layout["maxPasses"] as? Int, 2)
        XCTAssertNotNil(layout["provisional"])
    }
}
