#if os(iOS)
import ExactCore
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactControls

/// Issue #3287: what a route's bars, its search and its content-scroller search read in
/// a list's rows, menus judged apart from them, and the page passes a row's lifted scroller needs.
extension ListRowsPerRowIOSTests {
    /// A header or bottom-toolbar item reads its target whole, a menu section included.
    /// Moving a plain row out of a target, or renaming one, syncs navigation, so the
    /// bar item's pull-down follows; rows after the last watched row still skip it.
    func testBarItemTargetsInRowsSyncNavigation() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit bars and menus are disabled while agent paints") }
        let (session, window) = hostedSession("bar-item-targets")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "diary"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary", "navigationScroll": "diary-list"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 905, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Diary"]],
            ["op": "create", "id": 6, "kind": "view", "props": ["toolbarPlacement": "bottom", "accessibilityRole": "toolbar"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "diary-list"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
            // Row 20: the header item's popover, its rows in a section with a plain text.
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "create", "id": 25, "kind": "view", "props": ["id": "hdr-pop", "popover": "auto"]],
            ["op": "create", "id": 50, "kind": "scroll", "props": ["accessibilityRole": "group"]],
            ["op": "create", "id": 27, "kind": "text", "props": ["text": "Not a button"]],
            // Row 30: the bottom-toolbar item's popover, with a plain text.
            ["op": "create", "id": 30, "kind": "view"],
            ["op": "create", "id": 35, "kind": "view", "props": ["id": "bot-pop", "popover": "auto"]],
            ["op": "create", "id": 37, "kind": "text", "props": ["text": "Not a button either"]],
        ] + labelButton(40, textID: 41, "More", props: ["popovertarget": "hdr-pop"])
          + labelButton(7, textID: 8, "Log", props: ["popovertarget": "bot-pop"])
          + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + labelButton(26, textID: 28, "Copy", props: ["popovertarget": "hdr-pop", "popovertargetaction": "hide"], handlers: ["press"])
          + labelButton(36, textID: 39, "Add", props: ["popovertarget": "bot-pop", "popovertargetaction": "hide"], handlers: ["press"])
          + plainRow(60, textID: 61, "Oats", y: 132.0)
          + plainRow(70, textID: 71, "Eggs", y: 176.0) + [
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 50, "ids": [26, 27]],
            ["op": "children", "id": 25, "ids": [50]],
            ["op": "children", "id": 20, "ids": [25]],
            ["op": "children", "id": 35, "ids": [36, 37]],
            ["op": "children", "id": 30, "ids": [35]],
            ["op": "children", "id": 5, "ids": [10, 20, 30, 60, 70]],
            ["op": "children", "id": 3, "ids": [905, 40]],
            ["op": "children", "id": 6, "ids": [7]],
            ["op": "children", "id": 2, "ids": [3, 5, 6]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 756.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 800.0, "w": 390.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ], segments: [segmented(11, [12])]))
        let route = try XCTUnwrap(p.navigationHost.activeRoute)
        let headerItem = try XCTUnwrap(route.barItemsMade[40]), toolbarItem = try XCTUnwrap(route.bottomToolbar?.barItemsMade[7])
        XCTAssertNil(headerItem.bar.menu, "the header item's popover holds a plain text")
        XCTAssertNil(toolbarItem.bar.menu, "the bottom-toolbar item's popover holds a plain text")

        var navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "props", "id": 71, "set": ["text": "Poached Eggs"]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "a row after the last watched row skips nav sync")

        // A move's two ops, each in its own batch: the destination's, then the section's own.
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "children", "id": 60, "ids": [61, 27]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "moving a row out of a header target's section runs nav sync")
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "children", "id": 50, "ids": [26]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "a header target's section's own children op runs nav sync")
        XCTAssertNotNil(route.barItemsMade[40]?.bar.menu, "the header item pulls down once its section holds only buttons")

        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "children", "id": 70, "ids": [71, 37]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "moving a row out of a bottom-toolbar target runs nav sync")
        XCTAssertNotNil(route.bottomToolbar?.barItemsMade[7]?.bar.menu, "the bottom-toolbar item pulls down once its popover is a menu")

        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "props", "id": 35, "set": ["accessibilityLabel": "Meals"]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "renaming a bottom-toolbar target runs nav sync")
        XCTAssertEqual(route.bottomToolbar?.barItemsMade[7]?.bar.menu?.title, "Meals")
    }

    /// A header item playing its exit invokes nothing: with its popover gone and no other
    /// menu on the page, a row fill finds no invoked name and no menu node.
    func testExitingHeaderItemInvokesNothing() throws {
        let (session, window) = hostedSession("exiting-header-item")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "diary"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 905, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Diary"]],
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 45, "kind": "view", "props": ["id": "hdr-pop", "popover": "auto"]],
        ] + labelButton(40, textID: 41, "More", props: ["popovertarget": "hdr-pop"])
          + labelButton(46, textID: 47, "Copy", props: [:], handlers: ["press"])
          + plainRow(20, textID: 21, "Oats", y: 0.0) + [
            ["op": "children", "id": 45, "ids": [46]],
            ["op": "children", "id": 3, "ids": [905, 40]],
            ["op": "children", "id": 5, "ids": [20]],
            ["op": "children", "id": 2, "ids": [3, 5, 45]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 800.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ]))
        p.apply(wireBatch([
            ["op": "exit", "id": 40],
            ["op": "children", "id": 3, "ids": [905]],
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "destroy", "id": 47], ["op": "destroy", "id": 46], ["op": "destroy", "id": 45],
        ]))
        let exiting = try XCTUnwrap(p.leaving[40]?.view, "the header item is playing its exit")
        XCTAssertNil(p.views[40])
        XCTAssertTrue(exiting.isDescendant(of: try XCTUnwrap(p.views[3])), "it stays in the header until its exit ends")

        p.apply(wireBatch(plainRow(30, textID: 31, "Eggs", y: 44.0) + [["op": "children", "id": 5, "ids": [20, 30]]]))
        let menus = try XCTUnwrap(p.listRowDependencies).menus(in: p)
        XCTAssertTrue(menus.allInvoked.isEmpty)
        XCTAssertFalse(menus.hasMenus)
    }

    /// A fixed-position scroller in a row is held outside the list, but rows are found in
    /// the authored tree: a batch in its row still runs the page passes that keep the
    /// scroller's reading position.
    func testFixedPositionScrollerInARowKeepsThePagePasses() throws {
        let (session, window) = hostedSession("fixed-scroller-in-row")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "create", "id": 60, "kind": "view", "props": ["fixedHost": "viewport:20", "scrollFollowEnd": "true"],
             "style": ["overflow_y": "auto"]],
            ["op": "create", "id": 61, "kind": "text", "props": ["text": "Log"]],
        ] + plainRow(30, textID: 31, "Oats", y: 44.0) + [
            ["op": "children", "id": 60, "ids": [61]],
            ["op": "children", "id": 20, "ids": [60]],
            ["op": "children", "id": 5, "ids": [20, 30]],
            ["op": "children", "id": 1, "ids": [5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 20, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 60, "x": 0.0, "y": 600.0, "w": 390.0, "h": 200.0],
            ["op": "content", "id": 60, "w": 390.0, "h": 800.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ]))
        let fixed = try XCTUnwrap(p.views[60])
        XCTAssertTrue(p.fixedOverlay.isLifted(fixed), "the scroller is held in the fixed overlay")
        XCTAssertFalse(fixed.isDescendant(of: try XCTUnwrap(p.views[5])))
        XCTAssertTrue(p.scrollers.contains(60))

        let grow = wireBatch([["op": "content", "id": 60, "w": 390.0, "h": 1200.0]])
        p.listRowDependencies = nil
        XCTAssertTrue(p.onlyListRows(grow), "the scroller sits in a plain row")
        XCTAssertTrue(try XCTUnwrap(p.listRowDependencies).nestedScrollers)
        XCTAssertFalse(p.onlyRowFill(grow), "growing a row's scroller runs the page passes")
    }

    /// The content-scroller search skips hidden and fixed-position wrappers, so a scroller
    /// behind one is still watched: revealing a wrapper, or ending its lift, syncs navigation,
    /// and the route then holds the scroller the search finds.
    func testRevealingHiddenOrFixedScrollerRowUnderSearchedHorizontalPortSyncsNavigation() throws {
        let (session, window) = hostedSession("hidden-fixed-scroller-row")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        func hatch() -> ObjectIdentifier? { p.navigationHost.activeRoute?.projected?.scroll }
        func searchFinds() -> ObjectIdentifier? {
            p.navigationHost.activeRoute.flatMap { p.navigationHost.contentScrollView(of: $0) }.map(ObjectIdentifier.init)
        }

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "home"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "home"]],
            ["op": "create", "id": 903, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 904, "kind": "text", "props": ["semanticTag": "h1", "text": "Home"]],
            ["op": "create", "id": 5, "kind": "scroll", "style": ["overflow_x": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
            // Row 20: display:none wrapper holding vertical scroller 21.
            ["op": "create", "id": 20, "kind": "view", "style": ["display": "none"]],
            ["op": "create", "id": 21, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            // Row 24: visible wrapper holding hidden intermediate 25 -> vertical scroller 26.
            ["op": "create", "id": 24, "kind": "view"],
            ["op": "create", "id": 25, "kind": "view", "style": ["display": "none"]],
            ["op": "create", "id": 26, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            // Row 28: fixed wrapper lifted into FixedOverlay holding box 280 -> vertical scroller 29 (depth 5).
            ["op": "create", "id": 28, "kind": "view", "props": ["fixedHost": "viewport:5"]],
            ["op": "create", "id": 280, "kind": "view", "props": ["accessibilityLabel": "wrap280"]],
            ["op": "create", "id": 29, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            // Row 30: visible wrapper holding box 300 -> vertical scroller 31 (depth 5, initially selected).
            ["op": "create", "id": 30, "kind": "view"],
            ["op": "create", "id": 300, "kind": "view", "props": ["accessibilityLabel": "wrap300"]],
            ["op": "create", "id": 31, "kind": "scroll", "style": ["overflow_y": "scroll"]],
        ] + labelButton(12, textID: 13, "A", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"]) + [
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "children", "id": 25, "ids": [26]],
            ["op": "children", "id": 24, "ids": [25]],
            ["op": "children", "id": 280, "ids": [29]],
            ["op": "children", "id": 28, "ids": [280]],
            ["op": "children", "id": 300, "ids": [31]],
            ["op": "children", "id": 30, "ids": [300]],
            ["op": "children", "id": 5, "ids": [10, 20, 24, 28, 30]],
            ["op": "children", "id": 903, "ids": [904]],
            ["op": "children", "id": 2, "ids": [903, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
            ["op": "frame", "id": 21, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
            ["op": "frame", "id": 26, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
            ["op": "frame", "id": 29, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
            ["op": "frame", "id": 31, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
            ["op": "content", "id": 5, "w": 1560.0, "h": 400.0],
            ["op": "content", "id": 21, "w": 390.0, "h": 1600.0],
            ["op": "content", "id": 26, "w": 390.0, "h": 1600.0],
            ["op": "content", "id": 29, "w": 390.0, "h": 1600.0],
            ["op": "content", "id": 31, "w": 390.0, "h": 1600.0],
        ], segments: [segmented(11, [12])]))
        let scroll21 = try XCTUnwrap(p.views[21]?.scrollView)
        let scroll26 = try XCTUnwrap(p.views[26]?.scrollView)
        let scroll29 = try XCTUnwrap(p.views[29]?.scrollView)
        let scroll31 = try XCTUnwrap(p.views[31]?.scrollView)
        XCTAssertTrue(p.fixedOverlay.isLifted(try XCTUnwrap(p.views[28])))
        waitFor("initially projects visible vertical scroller 31") { hatch() == ObjectIdentifier(scroll31) }

        var navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "create", "id": 40, "kind": "view"], ["op": "children", "id": 5, "ids": [10, 20, 24, 28, 30, 40]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "plain tail fill skips nav sync")

        // Clearing fixedHost restores row 28 at the end of list 5 (after row 30), so 31 still wins.
        // The next plain-row fill reorders 28 back before 30 in UIKit, so it must sync and pick 29.
        for (ops, expected, step) in [
            ([["op": "props", "id": 28, "clear": ["fixedHost"]]], scroll31, "ending row 28's lift"),
            ([["op": "create", "id": 42, "kind": "view"], ["op": "children", "id": 5, "ids": [10, 20, 24, 28, 30, 40, 42]]],
             scroll29, "next fill reordering restored row 28 back before row 30"),
        ] as [([[String: Any]], UIScrollView, String)] {
            navBefore = p.navigationHost.syncCalls
            p.apply(wireBatch(ops))
            XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "\(step) syncs navigation")
            XCTAssertEqual(hatch(), ObjectIdentifier(expected), "after \(step), route holds expected scroller")
            XCTAssertEqual(hatch(), searchFinds(), "after \(step), route matches search")
        }

        // Once mounted order matches authored order again, the following plain tail fill skips nav sync.
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "create", "id": 44, "kind": "view"], ["op": "children", "id": 5, "ids": [10, 20, 24, 28, 30, 40, 42, 44]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "plain tail fill after mounted order reconciles skips nav sync")

        for (ops, expected, step) in [
            ([["op": "style", "id": 25, "style": ["display": "block"]]], scroll26, "revealing wrapper 25 in row 24"),
            ([["op": "style", "id": 20, "style": ["display": "block"]]], scroll21, "revealing row 20"),
        ] as [([[String: Any]], UIScrollView, String)] {
            navBefore = p.navigationHost.syncCalls
            p.apply(wireBatch(ops))
            XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "\(step) syncs navigation")
            XCTAssertEqual(hatch(), ObjectIdentifier(expected), "after \(step), route holds expected scroller")
            XCTAssertEqual(hatch(), searchFinds(), "after \(step), route matches search")
        }
    }

    /// A header search field's results are the one element under the route with the id its
    /// `aria-controls` names (`searchResult(named:in:)`). Giving a row that id, or taking it
    /// away, syncs navigation; plain fills of either list skip it.
    func testHeaderSearchControlledIDInListRowSyncsNavigation() throws {
        let (session, window) = hostedSession("search-controls-id")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1), snapshot(8, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "home"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "home", "navigationScroll": "main-list"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 904, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Diary"]],
            ["op": "create", "id": 905, "kind": "input", "props": ["type": "search", "accessibilityControls": "results"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "main-list"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 8, "kind": "list", "props": ["id": "results"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
        ] + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + plainRow(20, textID: 21, "Oats", y: 44.0)
          + plainRow(80, textID: 81, "Result 0", y: 0.0) + [
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 5, "ids": [10, 20]],
            ["op": "children", "id": 8, "ids": [80]],
            ["op": "children", "id": 3, "ids": [904, 905]],
            ["op": "children", "id": 2, "ids": [3, 5, 8]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 800.0],
            ["op": "frame", "id": 8, "x": 0.0, "y": 44.0, "w": 390.0, "h": 800.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
            ["op": "content", "id": 8, "w": 390.0, "h": 1400.0],
        ], segments: [segmented(11, [12])]))
        let routeNode = try XCTUnwrap(p.views[2]), resultsList = try XCTUnwrap(p.views[8])
        XCTAssertTrue(p.navigationHost.searchResult(named: "results", in: routeNode) === resultsList)

        // Plain fills of both the main list and the results list skip navigation sync.
        var navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch(plainRow(30, textID: 31, "Eggs", y: 88.0) + [
            ["op": "children", "id": 5, "ids": [10, 20, 30]],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "plain main-list fill skips nav sync")
        p.apply(wireBatch(plainRow(82, textID: 83, "Result 1", y: 44.0) + [
            ["op": "children", "id": 8, "ids": [80, 82]],
            ["op": "content", "id": 8, "w": 390.0, "h": 1400.0],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "plain fill of the results list itself skips nav sync")

        // Giving a plain row the search results ID breaks uniqueness and must sync navigation.
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "props", "id": 20, "set": ["id": "results"]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "setting search-controlled ID on a row must sync nav")
        XCTAssertNil(p.navigationHost.searchResult(named: "results", in: routeNode))

        // Removing that duplicate ID restores uniqueness and must sync navigation.
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "props", "id": 20, "clear": ["id"]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "clearing duplicate search-controlled ID must sync nav")
        XCTAssertTrue(p.navigationHost.searchResult(named: "results", in: routeNode) === resultsList)

        // Creating a new row with the search results ID also syncs navigation; dropping it syncs again.
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([
            ["op": "create", "id": 40, "kind": "view", "props": ["id": "results"]],
            ["op": "children", "id": 5, "ids": [10, 20, 30, 40]],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "creating row with search-controlled ID must sync nav")
        XCTAssertNil(p.navigationHost.searchResult(named: "results", in: routeNode))

        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([
            ["op": "children", "id": 5, "ids": [10, 20, 30]],
            ["op": "destroy", "id": 40],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "dropping row with search-controlled ID must sync nav")
        XCTAssertTrue(p.navigationHost.searchResult(named: "results", in: routeNode) === resultsList)
    }

    /// A bar item finds its popover target by name (`Invocation`: the first in tree order) and reads
    /// it whole, not by where its row sits (`ListRowsIOSTests.testWhatAHeaderButtonNamesIsReadInsideTheRows`).
    /// Moving the row that holds it syncs menus and leaves the navigation projection as a full
    /// sync computes it; destroying the target syncs navigation.
    func testReorderingRowHoldingBarItemTargetKeepsNavigationProjectionEqualToFullSync() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit bars and menus are disabled while agent paints") }
        let (session, window) = hostedSession("bar-target-reorder")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "diary"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary", "navigationScroll": "diary-list"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 905, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Diary"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "diary-list"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "create", "id": 25, "kind": "view", "props": ["id": "hdr-pop", "popover": "auto", "accessibilityLabel": "Diary Actions"]],
        ] + labelButton(40, textID: 41, "More", props: ["popovertarget": "hdr-pop"])
          + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + labelButton(26, textID: 28, "Copy", props: ["popovertarget": "hdr-pop", "popovertargetaction": "hide"], handlers: ["press"])
          + plainRow(30, textID: 31, "Oats", y: 88.0) + [
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 25, "ids": [26]],
            ["op": "children", "id": 20, "ids": [25]],
            ["op": "children", "id": 5, "ids": [10, 20, 30]],
            ["op": "children", "id": 3, "ids": [905, 40]],
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 800.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ], segments: [segmented(11, [12])]))
        let route = try XCTUnwrap(p.navigationHost.activeRoute)
        XCTAssertEqual(route.barItemsMade[40]?.bar.menu?.title, "Diary Actions")

        // Swapping row 1 (holding hdr-pop) and row 2 syncs menus; nav projection matches a full sync.
        var navBefore = p.navigationHost.syncCalls, menuBefore = p.menus.kept.syncCount
        p.apply(wireBatch([["op": "children", "id": 5, "ids": [10, 30, 20]]]))
        XCTAssertEqual(p.menus.kept.syncCount, menuBefore + 1, "moving a row holding a popover syncs menus")
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "reordering target row keeps rows-only nav path")
        let sourceBeforeOracle = route.projectedSource, menuTitleBeforeOracle = route.barItemsMade[40]?.bar.menu?.title
        p.navigationHost.sync(wireBatch([]))
        XCTAssertEqual(route.projectedSource, sourceBeforeOracle, "full nav sync produces the exact same header projection")
        XCTAssertEqual(route.barItemsMade[40]?.bar.menu?.title, menuTitleBeforeOracle)

        // Destroying the target row syncs navigation and clears the bar item's menu.
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([
            ["op": "children", "id": 5, "ids": [10, 30]],
            ["op": "destroy", "id": 28], ["op": "destroy", "id": 26], ["op": "destroy", "id": 25], ["op": "destroy", "id": 20],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "destroying a bar-item target syncs navigation")
        XCTAssertNil(route.barItemsMade[40]?.bar.menu)
    }

    /// Menus are judged apart from the projection: with a closed menu in row 0 and a radiogroup
    /// in row 8, toggling a radio syncs navigation and segments and runs no `MenuHost.sync`.
    func testTogglingRadiogroupRowAfterClosedMenuRowSkipsMenuSync() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit bars and menus are disabled while agent paints") }
        let (session, window) = hostedSession("radio-after-menu")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        let segHost = try XCTUnwrap(p.segments as? SegmentHost)

        var ops: [[String: Any]] = [
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "diary"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary", "navigationScroll": "diary-list"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 905, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Diary"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "diary-list"], "style": ["overflow_y": "scroll"]],
            // Row 10 (index 0): closed menu invoker + popover.
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 15, "kind": "view", "props": ["id": "row-menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(11, textID: 12, "Actions", props: ["popovertarget": "row-menu"])
          + labelButton(16, textID: 17, "Copy", props: ["popovertarget": "row-menu", "popovertargetaction": "hide"], handlers: ["press"])
        var listIDs = [10]
        for idx in 1...7 {
            let row = 100 + idx * 10
            listIDs.append(row)
            ops += plainRow(row, textID: row + 1, "Meal \(idx)", y: Double(idx * 44))
        }
        // Row 200 (index 8): unrelated radiogroup.
        listIDs.append(200)
        ops += [
            ["op": "create", "id": 200, "kind": "view"],
            ["op": "create", "id": 201, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
        ] + labelButton(202, textID: 203, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + labelButton(204, textID: 205, "Planned", props: ["accessibilityRole": "radio", "accessibilityChecked": "false"], handlers: ["press"]) + [
            ["op": "children", "id": 15, "ids": [16]],
            ["op": "children", "id": 10, "ids": [11, 15]],
            ["op": "children", "id": 201, "ids": [202, 204]],
            ["op": "children", "id": 200, "ids": [201]],
            ["op": "children", "id": 5, "ids": listIDs],
            ["op": "children", "id": 3, "ids": [905]],
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 800.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ]
        p.apply(wireBatch(ops, segments: [segmented(201, [202, 204])]))
        XCTAssertNotNil(p.menus.overlays[11], "row 0 menu overlay is mounted")

        // Toggling the radio in row 8 syncs navigation and segments, but runs 0 menu syncs.
        let navBefore = p.navigationHost.syncCalls, segBefore = segHost.syncCount, menuBefore = p.menus.kept.syncCount
        p.apply(wireBatch([
            ["op": "props", "id": 202, "set": ["accessibilityChecked": "false"]],
            ["op": "props", "id": 204, "set": ["accessibilityChecked": "true"]],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "radio toggle syncs navigation")
        XCTAssertEqual(segHost.syncCount, segBefore + 1, "radio toggle syncs segments")
        XCTAssertEqual(p.menus.kept.syncCount, menuBefore, "radio toggle in row 8 skips MenuHost.sync when row 0 menu is closed")

        // Oracle: full menu sync changes nothing after the skipped toggle.
        let overlayBefore = p.menus.overlays[11], shapeBefore = p.menus.menuShapes[11]
        p.menus.sync()
        XCTAssertTrue(p.menus.overlays[11] === overlayBefore)
        XCTAssertEqual(p.menus.menuShapes[11], shapeBefore)
    }

    /// A flat box moved into a list the content-scroller search reads takes its flat
    /// descendants' rows with it, in the same batch or the next: making one of them a
    /// vertical scroller there syncs navigation.
    func testMovingFlatBoxWithFlatDescendantSyncsNavigationOnScrollerStyle() throws {
        let (session, window) = hostedSession("flat-box-move-scroller")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        func hatch() -> ObjectIdentifier? { p.navigationHost.activeRoute?.projected?.scroll }

        func setupTree(splitBatches: Bool) throws {
            p.reset()
            p.apply(wireBatch([
                ["op": "collections", "items": [snapshot(5, revision: 1), snapshot(6, revision: 1)]],
                ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "home"]],
                ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "home"]],
                ["op": "create", "id": 903, "kind": "view", "props": ["semanticTag": "header"]],
                ["op": "create", "id": 904, "kind": "text", "props": ["semanticTag": "h1", "text": "Home"]],
                // Horizontal virtualized list 6 (depth 2, in `searched`) holding radiogroup row 15 and plain row 30 (depth 3).
                ["op": "create", "id": 6, "kind": "list", "style": ["overflow_x": "scroll"]],
                ["op": "create", "id": 15, "kind": "view"],
                ["op": "create", "id": 16, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
                ["op": "create", "id": 30, "kind": "view", "props": ["accessibilityLabel": "row30"]],
                // Deeper chain 400 -> 401 -> 402 -> 403 -> 5 (vertical list at depth 6, not in `searched`).
                ["op": "create", "id": 400, "kind": "view", "props": ["accessibilityLabel": "w400"]],
                ["op": "create", "id": 401, "kind": "view", "props": ["accessibilityLabel": "w401"]],
                ["op": "create", "id": 402, "kind": "view", "props": ["accessibilityLabel": "w402"]],
                ["op": "create", "id": 403, "kind": "view", "props": ["accessibilityLabel": "w403"]],
                ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
                ["op": "create", "id": 10, "kind": "view", "props": ["accessibilityLabel": "row10"]],
                // Flat box 25 -> flat leaf 26 inside row 10 of list 5.
                ["op": "create", "id": 25, "kind": "view", "style": ["width": 20.0, "height": 20.0, "background_color": [[0, 0, 0, 0], [0, 255, 0, 255]]]],
                ["op": "create", "id": 26, "kind": "view", "style": ["width": 10.0, "height": 10.0, "background_color": [[0, 0, 0, 0], [0, 0, 255, 255]]]],
            ] + labelButton(17, textID: 18, "A", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"]) + [
                ["op": "children", "id": 16, "ids": [17]],
                ["op": "children", "id": 15, "ids": [16]],
                ["op": "children", "id": 6, "ids": [15, 30]],
                ["op": "children", "id": 25, "ids": [26]],
                ["op": "children", "id": 10, "ids": [25]],
                ["op": "children", "id": 5, "ids": [10]],
                ["op": "children", "id": 403, "ids": [5]],
                ["op": "children", "id": 402, "ids": [403]],
                ["op": "children", "id": 401, "ids": [402]],
                ["op": "children", "id": 400, "ids": [401]],
                ["op": "children", "id": 903, "ids": [904]],
                ["op": "children", "id": 2, "ids": [903, 6, 400]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
                ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 390.0, "h": 200.0],
                ["op": "frame", "id": 5, "x": 0.0, "y": 200.0, "w": 390.0, "h": 400.0],
                ["op": "content", "id": 6, "w": 800.0, "h": 200.0],
                ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
            ], segments: [segmented(16, [17])]))
            XCTAssertTrue(p.flats.isFlat(25) && p.flats.isFlat(26), "25 and 26 must start flat")
            let scroll5 = try XCTUnwrap(p.views[5]?.scrollView)
            waitFor("initially selects deeper vertical list 5") { hatch() == ObjectIdentifier(scroll5) }

            // Cache row ownership for flat leaf 26 under list 5 via a row-fill style batch.
            p.apply(wireBatch([["op": "style", "id": 26, "style": ["background_color": [[0, 0, 0, 0], [255, 0, 0, 255]]]]]))
            XCTAssertNotNil(p.listRowDependencies, "rowFill keeps listRowDependencies with cached flat leaf 26")

            let navBefore = p.navigationHost.syncCalls
            if splitBatches {
                p.apply(wireBatch([["op": "children", "id": 10, "ids": []], ["op": "children", "id": 30, "ids": [25]]]))
                XCTAssertNil(p.listRowDependencies, "moving a flat box between parents must drop listRowDependencies")
                p.apply(wireBatch([["op": "style", "id": 26, "style": ["overflow_y": "scroll"]]]))
            } else {
                p.apply(wireBatch([
                    ["op": "children", "id": 10, "ids": []],
                    ["op": "children", "id": 30, "ids": [25]],
                    ["op": "style", "id": 26, "style": ["overflow_y": "scroll"]],
                ]))
            }
            let scroll26 = try XCTUnwrap(p.views[26]?.scrollView)
            XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "making moved flat leaf 26 a vertical scroller under searched list 6 must sync nav (split=\(splitBatches))")
            XCTAssertEqual(hatch(), ObjectIdentifier(scroll26), "route must follow shallower scroller 26 (split=\(splitBatches))")
        }

        try setupTree(splitBatches: false)
        try setupTree(splitBatches: true)
    }

    /// A button inside a `role="toolbar" toolbarPlacement="bottom"` nested within a route's
    /// header is still projected by the header: renaming its target popover in a list row must
    /// run navigation sync and update the bar item's menu title.
    func testHeaderButtonInsideInnerBottomToolbarTracksPopoverTargetInListRow() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit bars and menus are disabled while agent paints") }
        let (session, window) = hostedSession("header-inner-toolbar-popover")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "diary"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary", "navigationScroll": "diary-list"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 905, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Diary"]],
            ["op": "create", "id": 42, "kind": "view", "props": ["accessibilityRole": "toolbar", "toolbarPlacement": "bottom"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "diary-list"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "create", "id": 25, "kind": "view", "props": ["id": "hdr-pop", "popover": "auto", "accessibilityLabel": "Old Actions"]],
        ] + labelButton(40, textID: 41, "More", props: ["popovertarget": "hdr-pop"])
          + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + labelButton(26, textID: 28, "Copy", props: ["popovertarget": "hdr-pop", "popovertargetaction": "hide"], handlers: ["press"])
          + plainRow(30, textID: 31, "Oats", y: 88.0) + [
            ["op": "children", "id": 42, "ids": [40]],
            ["op": "children", "id": 3, "ids": [905, 42]],
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 25, "ids": [26]],
            ["op": "children", "id": 20, "ids": [25]],
            ["op": "children", "id": 5, "ids": [10, 20, 30]],
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 800.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ], segments: [segmented(11, [12])]))
        let route = try XCTUnwrap(p.navigationHost.activeRoute)
        XCTAssertEqual(route.barItemsMade[40]?.bar.menu?.title, "Old Actions")

        var navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "props", "id": 31, "set": ["text": "Baked Oats"]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "plain row edit skips nav sync")

        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "props", "id": 25, "set": ["accessibilityLabel": "New Actions"]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "renaming popover targeted through inner toolbar in header syncs nav")
        XCTAssertEqual(route.barItemsMade[40]?.bar.menu?.title, "New Actions")
    }

    /// On a route without `navigationScroll` whose content scroller is a direct child vertical
    /// scroller (depth 2), a sibling horizontal list is never entered by `firstVerticalScroller`.
    /// Retiring or filling rows holding horizontal swipe scrollers (or deeper vertical scrollers)
    /// inside that sibling list skips navigation and segment syncs.
    func testSiblingHorizontalListRetiringScrollerRowSkipsSyncWhenRouteHasVerticalScroller() throws {
        let (session, window) = hostedSession("sibling-horizontal-list-retire")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        let segHost = try XCTUnwrap(p.segments as? SegmentHost)

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1), snapshot(6, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "home"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "home"]],
            ["op": "create", "id": 903, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 904, "kind": "text", "props": ["semanticTag": "h1", "text": "Home"]],
            // Direct child vertical list 5 (depth 2: selected by firstVerticalScroller) and sibling horizontal list 6.
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 6, "kind": "list", "style": ["overflow_x": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "scroll", "style": ["overflow_x": "scroll"]],
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "create", "id": 21, "kind": "scroll", "style": ["overflow_x": "scroll"]],
            ["op": "create", "id": 30, "kind": "view"],
            ["op": "create", "id": 31, "kind": "scroll", "style": ["overflow_y": "scroll"]],
        ] + plainRow(50, textID: 51, "Main 0", y: 0.0) + [
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "children", "id": 30, "ids": [31]],
            ["op": "children", "id": 6, "ids": [10, 20, 30]],
            ["op": "children", "id": 5, "ids": [50]],
            ["op": "children", "id": 903, "ids": [904]],
            ["op": "children", "id": 2, "ids": [903, 5, 6]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 400.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 444.0, "w": 390.0, "h": 200.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0],
            ["op": "frame", "id": 21, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0],
            ["op": "frame", "id": 31, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
            ["op": "content", "id": 6, "w": 900.0, "h": 200.0],
        ]))
        let scroll5 = try XCTUnwrap(p.views[5]?.scrollView)
        waitFor("projects sibling vertical list 5") { p.navigationHost.activeRoute?.projected?.scroll == ObjectIdentifier(scroll5) }

        let navBefore = p.navigationHost.syncCalls, segBefore = segHost.syncCount, menuBefore = p.menus.kept.syncCount
        // Retire row 20 holding horizontal swipe scroller 21.
        p.apply(wireBatch([
            ["op": "destroy", "id": 21],
            ["op": "destroy", "id": 20],
            ["op": "children", "id": 6, "ids": [10, 30]],
        ]))
        // Retire row 30 holding deeper vertical scroller 31 (depth 4 > search depth 2).
        p.apply(wireBatch([
            ["op": "destroy", "id": 31],
            ["op": "destroy", "id": 30],
            ["op": "children", "id": 6, "ids": [10]],
        ]))
        // Fill a new row 40 holding a horizontal swipe scroller 41.
        p.apply(wireBatch([
            ["op": "create", "id": 40, "kind": "view"],
            ["op": "create", "id": 41, "kind": "scroll", "style": ["overflow_x": "scroll"]],
            ["op": "children", "id": 40, "ids": [41]],
            ["op": "children", "id": 6, "ids": [10, 40]],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "retiring/filling scroller rows in sibling horizontal list runs 0 nav syncs")
        XCTAssertEqual(segHost.syncCount, segBefore, "retiring/filling scroller rows in sibling horizontal list runs 0 segment syncs")
        XCTAssertEqual(p.menus.kept.syncCount, menuBefore, "retiring/filling scroller rows in sibling horizontal list runs 0 menu syncs")
        XCTAssertEqual(p.navigationHost.activeRoute?.projected?.scroll, ObjectIdentifier(scroll5))
    }

    /// Under a searched horizontal scroll holding a hidden or fixed-lifted non-scrolling
    /// `<scroll>` wrapper, creating/styling a vertical scroller inside that wrapper OR moving an
    /// existing vertical scroller from a deeper vertical scroller into it before revealing must
    /// sync navigation so the route follows the shallower scroller.
    func testCreatingStylingOrMovingScrollerUnderHiddenNonScrollingScrollRowSyncsNavigation() throws {
        let (session, window) = hostedSession("hidden-nonscrolling-scroll-row")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        func hatch() -> ObjectIdentifier? { p.navigationHost.activeRoute?.projected?.scroll }

        func mountBase() throws {
            p.reset()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "home"]],
                ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "home"]],
                ["op": "create", "id": 903, "kind": "view", "props": ["semanticTag": "header"]],
                ["op": "create", "id": 904, "kind": "text", "props": ["semanticTag": "h1", "text": "Home"]],
                ["op": "create", "id": 6, "kind": "scroll", "style": ["overflow_x": "scroll"]],
                ["op": "create", "id": 10, "kind": "view"],
                ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
                // Hidden non-scrolling `<scroll 31>` (`scrollView == nil`, not in `searched` or `scrollers`) holding plain view 32.
                ["op": "create", "id": 31, "kind": "scroll", "style": ["display": "none"]],
                ["op": "create", "id": 32, "kind": "view", "props": ["accessibilityLabel": "child32"]],
                // Fixed-lifted non-scrolling `<scroll 35>` (`scrollView == nil`).
                ["op": "create", "id": 35, "kind": "scroll", "props": ["fixedHost": "viewport:6"]],
                // Sibling deeper branch: 50 (2) -> 51 (3) -> 52 (4) -> vertical scroll 60 (5) -> nested vertical scroll 100 (6).
                ["op": "create", "id": 50, "kind": "view", "props": ["accessibilityLabel": "b50"]],
                ["op": "create", "id": 51, "kind": "view", "props": ["accessibilityLabel": "b51"]],
                ["op": "create", "id": 52, "kind": "view", "props": ["accessibilityLabel": "b52"]],
                ["op": "create", "id": 60, "kind": "scroll", "style": ["overflow_y": "scroll"]],
                ["op": "create", "id": 100, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ] + labelButton(12, textID: 13, "A", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"]) + [
                ["op": "children", "id": 11, "ids": [12]],
                ["op": "children", "id": 10, "ids": [11]],
                ["op": "children", "id": 31, "ids": [32]],
                ["op": "children", "id": 6, "ids": [10, 31, 35]],
                ["op": "children", "id": 60, "ids": [100]],
                ["op": "children", "id": 52, "ids": [60]],
                ["op": "children", "id": 51, "ids": [52]],
                ["op": "children", "id": 50, "ids": [51]],
                ["op": "children", "id": 903, "ids": [904]],
                ["op": "children", "id": 2, "ids": [903, 6, 50]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
                ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
                ["op": "frame", "id": 60, "x": 0.0, "y": 400.0, "w": 390.0, "h": 400.0],
                ["op": "frame", "id": 100, "x": 0.0, "y": 0.0, "w": 390.0, "h": 300.0],
                ["op": "content", "id": 6, "w": 800.0, "h": 400.0],
                ["op": "content", "id": 60, "w": 390.0, "h": 1400.0],
                ["op": "content", "id": 100, "w": 390.0, "h": 1400.0],
            ], segments: [segmented(11, [12])]))
            XCTAssertNil(p.views[31]?.scrollView)
            XCTAssertNil(p.views[35]?.scrollView)
            let scroll60 = try XCTUnwrap(p.views[60]?.scrollView)
            waitFor("initially selects deeper vertical scroll 60") { hatch() == ObjectIdentifier(scroll60) }
        }

        // 1. Creating a vertical scroller under hidden `<scroll 31>` and revealing 31 in one batch.
        try mountBase()
        var navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([
            ["op": "create", "id": 33, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "frame", "id": 33, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
            ["op": "content", "id": 33, "w": 390.0, "h": 1400.0],
            ["op": "children", "id": 31, "ids": [32, 33]],
            ["op": "style", "id": 31, "style": ["display": "block"]],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "creating vertical scroller under hidden <scroll> row syncs nav")
        XCTAssertEqual(hatch(), ObjectIdentifier(try XCTUnwrap(p.views[33]?.scrollView)))

        // 2. Styling existing child 32 into a vertical scroller and revealing 31 in one batch.
        try mountBase()
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([
            ["op": "style", "id": 32, "style": ["overflow_y": "scroll"]],
            ["op": "frame", "id": 32, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
            ["op": "content", "id": 32, "w": 390.0, "h": 1400.0],
            ["op": "style", "id": 31, "style": ["display": "block"]],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "styling child under hidden <scroll> row to scroll vertically syncs nav")
        XCTAssertEqual(hatch(), ObjectIdentifier(try XCTUnwrap(p.views[32]?.scrollView)))

        // 3. Moving existing nested vertical scroller 100 out of scroll 60 into hidden `<scroll 31>`, then revealing 31.
        try mountBase()
        let scroll100 = try XCTUnwrap(p.views[100]?.scrollView)
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([
            ["op": "children", "id": 60, "ids": []],
            ["op": "children", "id": 31, "ids": [32, 100]],
            ["op": "style", "id": 31, "style": ["display": "block"]],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "moving nested vertical scroller into hidden <scroll> row syncs nav")
        XCTAssertEqual(hatch(), ObjectIdentifier(scroll100))

        // 4. Moving existing nested vertical scroller 100 into fixed-lifted `<scroll 35>`, then ending its lift.
        try mountBase()
        let fixedScroll100 = try XCTUnwrap(p.views[100]?.scrollView)
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([
            ["op": "children", "id": 60, "ids": []],
            ["op": "children", "id": 35, "ids": [100]],
            ["op": "props", "id": 35, "clear": ["fixedHost"]],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "moving nested vertical scroller into fixed <scroll> row syncs nav")
        XCTAssertEqual(hatch(), ObjectIdentifier(fixedScroll100))
    }

    /// A `<scroll overflow="visible">` (`scrollView == nil`) holding a radiogroup in row 0 and
    /// plain rows below it skips navigation and segment syncs when it does not wrap a route's
    /// content scroller (such as when `navigationScroll` names a scroller elsewhere).
    func testVisibleScrollNotWrappingContentScrollerKeepsRowsOnlyPath() throws {
        let (session, window) = hostedSession("visible-scroll-not-wrapper")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        let segHost = try XCTUnwrap(p.segments as? SegmentHost)

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "diary"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary", "navigationScroll": "main-list"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 905, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Diary"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "main-list"], "style": ["overflow_y": "scroll"]],
            // Non-scrolling `<scroll overflow="visible">` holding a radiogroup in row 0 and plain rows below.
            ["op": "create", "id": 6, "kind": "scroll"],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
        ] + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + labelButton(14, textID: 15, "Planned", props: ["accessibilityRole": "radio", "accessibilityChecked": "false"], handlers: ["press"])
          + plainRow(20, textID: 21, "Food 0", y: 44.0)
          + plainRow(50, textID: 51, "Main 0", y: 0.0) + [
            ["op": "children", "id": 11, "ids": [12, 14]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 6, "ids": [10, 20]],
            ["op": "children", "id": 5, "ids": [50]],
            ["op": "children", "id": 3, "ids": [905]],
            ["op": "children", "id": 2, "ids": [3, 5, 6]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 400.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 444.0, "w": 390.0, "h": 400.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ], segments: [segmented(11, [12, 14])]))
        XCTAssertNil(p.views[6]?.scrollView)
        XCTAssertFalse(try XCTUnwrap(p.views[6]).overflowClips)

        let navBefore = p.navigationHost.syncCalls, segBefore = segHost.syncCount, menuBefore = p.menus.kept.syncCount
        p.apply(wireBatch(plainRow(30, textID: 31, "Food 1", y: 88.0) + [["op": "children", "id": 6, "ids": [10, 20, 30]]]))
        p.apply(wireBatch([["op": "props", "id": 31, "set": ["text": "Food 1 updated"]]]))
        p.apply(wireBatch([["op": "destroy", "id": 31], ["op": "destroy", "id": 30], ["op": "children", "id": 6, "ids": [10, 20]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "fills/edits/retires below row 0 in visible <scroll> run 0 nav syncs")
        XCTAssertEqual(segHost.syncCount, segBefore, "fills/edits/retires below row 0 in visible <scroll> run 0 segment syncs")
        XCTAssertEqual(p.menus.kept.syncCount, menuBefore, "fills/edits/retires below row 0 in visible <scroll> run 0 menu syncs")

        // Toggling row 0's radiogroup inside the visible `<scroll>` still syncs navigation and segments.
        p.apply(wireBatch([
            ["op": "props", "id": 12, "set": ["accessibilityChecked": "false"]],
            ["op": "props", "id": 14, "set": ["accessibilityChecked": "true"]],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1)
        XCTAssertEqual(segHost.syncCount, segBefore + 1)
    }

    /// Moving a route's leading sibling into a plain list row via a destination-only `children`
    /// op exposes the header as the route's first child and must sync navigation so its title
    /// projects; once inside the list, moving that node between plain rows stays rows-only.
    func testMovingRouteLeadingChildIntoPlainRowProjectsHeaderTitle() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit bars are disabled while agent paints") }
        let (session, window) = hostedSession("move-route-leading-child")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "diary"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary", "navigationScroll": "diary-list"]],
            ["op": "create", "id": 8, "kind": "view", "props": ["accessibilityLabel": "Banner"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 905, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Diary"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "diary-list"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
        ] + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + plainRow(20, textID: 21, "Food 0", y: 44.0)
          + plainRow(30, textID: 31, "Food 1", y: 88.0) + [
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 5, "ids": [10, 20, 30]],
            ["op": "children", "id": 3, "ids": [905]],
            ["op": "children", "id": 2, "ids": [8, 3, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 8, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 44.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 88.0, "w": 390.0, "h": 756.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ], segments: [segmented(11, [12])]))
        let route = try XCTUnwrap(p.navigationHost.activeRoute)
        XCTAssertNotEqual(route.navigationItem.title, "Diary", "leading banner blocks header projection")

        // Destination-only move of route child 8 into plain row 20 makes header 3 the route's first child.
        var navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "children", "id": 20, "ids": [21, 8]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "moving a route's child into a list row must run nav sync")
        XCTAssertEqual(route.navigationItem.title, "Diary", "header becomes first child and projects its title")

        // Once 8 is inside plain row 20, moving it into plain row 30 stays rows-only.
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "children", "id": 30, "ids": [31, 8]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "moving a plain child between plain rows skips nav sync")
    }

    /// A route's top and bottom scrollers are the kernel's (`edgeScrollers`, LLP 1123 rule 4). Plain
    /// fills in its named scroller, and below a radiogroup in the non-scrolling `<scroll>` that holds
    /// its bottom scroller, skip navigation sync; the batch that changes the registration syncs and
    /// moves `collapseScroll` and `edgeScroll` with it.
    func testEdgeScrollersOpUpdatesRouteEdgesAndRejectsRowsOnly() throws {
        let (session, window) = hostedSession("edge-scrollers-visible-scroll-wrapper")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "diary"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary", "navigationScroll": "top-scroll"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 905, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Diary"]],
            ["op": "create", "id": 4, "kind": "scroll", "props": ["id": "top-scroll"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 40, "kind": "text", "props": ["text": "Top 0"]],
            ["op": "create", "id": 6, "kind": "scroll"],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
            ["op": "create", "id": 20, "kind": "text", "props": ["text": "Middle"]],
            ["op": "create", "id": 30, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 31, "kind": "text", "props": ["text": "Bottom item"]],
        ] + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"]) + [
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 4, "ids": [40]],
            ["op": "children", "id": 30, "ids": [31]],
            ["op": "children", "id": 6, "ids": [10, 20, 30]],
            ["op": "children", "id": 3, "ids": [905]],
            ["op": "children", "id": 2, "ids": [3, 4, 6]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 44.0, "w": 390.0, "h": 300.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 344.0, "w": 390.0, "h": 500.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 20, "x": 0.0, "y": 44.0, "w": 390.0, "h": 56.0],
            ["op": "frame", "id": 30, "x": 0.0, "y": 100.0, "w": 390.0, "h": 400.0],
            ["op": "content", "id": 4, "w": 390.0, "h": 800.0],
            ["op": "content", "id": 30, "w": 390.0, "h": 900.0],
            ["op": "edgeScrollers", "id": 2, "edges": [4, 30]],
        ], segments: [segmented(11, [12])]))
        let route = try XCTUnwrap(p.navigationHost.activeRoute)
        XCTAssertNil(p.views[6]?.scrollView)
        XCTAssertTrue(route.collapseScroll === p.views[4])
        XCTAssertTrue(route.edgeScroll === p.views[30])

        var navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([
            ["op": "create", "id": 41, "kind": "text", "props": ["text": "Top 1"]],
            ["op": "children", "id": 4, "ids": [40, 41]],
            ["op": "content", "id": 4, "w": 390.0, "h": 844.0],
        ]))
        p.apply(wireBatch([
            ["op": "create", "id": 21, "kind": "text", "props": ["text": "Below"]],
            ["op": "children", "id": 6, "ids": [10, 20, 30, 21]],
            ["op": "frame", "id": 21, "x": 0.0, "y": 500.0, "w": 390.0, "h": 20.0],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "plain fills in the named scroller and below the radiogroup skip nav sync")
        XCTAssertTrue(route.edgeScroll === p.views[30])

        // Dropping the bottom scroller comes with the kernel's new registration, which syncs.
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([
            ["op": "children", "id": 6, "ids": [10, 20, 21]],
            ["op": "destroy", "id": 31],
            ["op": "destroy", "id": 30],
            ["op": "edgeScrollers", "id": 2, "edges": [4, NSNull()]],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "an edgeScrollers op runs nav sync")
        XCTAssertNil(route.edgeScroll, "edgeScroll clears with the kernel's bottom edge")
        XCTAssertNil(route.contentScrollView(for: .bottom))
        XCTAssertTrue(route.collapseScroll === p.views[4])
    }

    /// A `<scroll overflow="visible">` with no scroll backend and no flat children retains
    /// authored child order when its first child is a `fixedHost` radiogroup, keeping plain
    /// tail fills on the rows-only path.
    func testVisibleScrollWithFixedPositionRadiogroupKeepsRowsOnlyPath() throws {
        let (session, window) = hostedSession("visible-scroll-fixed-radio")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        let segHost = try XCTUnwrap(p.segments as? SegmentHost)

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "diary"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary", "navigationScroll": "main-list"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 905, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Diary"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "main-list"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 6, "kind": "scroll"],
            ["op": "create", "id": 10, "kind": "view", "props": ["accessibilityRole": "radiogroup", "fixedHost": "viewport:6"]],
            // Accessibility label keeps rows 20/30 views so `flats.children(of: 6)` is nil.
            ["op": "create", "id": 20, "kind": "view", "props": ["accessibilityLabel": "Row 0"]],
        ] + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + labelButton(14, textID: 15, "Planned", props: ["accessibilityRole": "radio", "accessibilityChecked": "false"], handlers: ["press"]) + [
            ["op": "children", "id": 10, "ids": [12, 14]],
            ["op": "children", "id": 6, "ids": [10, 20]],
            ["op": "children", "id": 3, "ids": [905]],
            ["op": "children", "id": 2, "ids": [3, 5, 6]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 400.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 444.0, "w": 390.0, "h": 400.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ], segments: [segmented(10, [12, 14])]))
        XCTAssertNil(p.views[6]?.scrollView)
        XCTAssertNil(p.flats.children(of: 6))
        XCTAssertTrue(p.fixedOverlay.isLifted(try XCTUnwrap(p.views[10])))

        let navBefore = p.navigationHost.syncCalls, segBefore = segHost.syncCount, menuBefore = p.menus.kept.syncCount
        p.apply(wireBatch([
            ["op": "create", "id": 30, "kind": "view", "props": ["accessibilityLabel": "Row 1"]],
            ["op": "children", "id": 6, "ids": [10, 20, 30]],
        ]))
        p.apply(wireBatch([
            ["op": "destroy", "id": 30],
            ["op": "children", "id": 6, "ids": [10, 20]],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "tail fills/retires after fixed radiogroup in visible <scroll> skip nav sync")
        XCTAssertEqual(segHost.syncCount, segBefore, "tail fills/retires skip segment sync")
        XCTAssertEqual(p.menus.kept.syncCount, menuBefore, "tail fills/retires skip menu sync")

        // Reordering the lifted radiogroup out of index 0 still runs full syncs.
        p.apply(wireBatch([["op": "children", "id": 6, "ids": [20, 10]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1)
    }

    /// On a route with automatic scroller selection and no vertical scroller, appending
    /// horizontal-only swipe scrollers after a radiogroup row in a horizontal list skips
    /// navigation and segment sync while still running page geometry (`onlyRowFill == false`), as
    /// does a textarea row with vertical overflow; giving one `overflow_y: scroll` syncs navigation
    /// and selects it.
    func testAppendingHorizontalSwipeScrollerAfterRadiogroupInHorizontalListSkipsNavSync() throws {
        let (session, window) = hostedSession("horiz-swipe-scroller-auto")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        let segHost = try XCTUnwrap(p.segments as? SegmentHost)
        func hatch() -> ObjectIdentifier? { p.navigationHost.activeRoute?.projected?.scroll }

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "home"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "home"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 905, "kind": "text", "props": ["semanticTag": "h1", "text": "Home"]],
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_x": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
        ] + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"]) + [
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 5, "ids": [10]],
            ["op": "children", "id": 3, "ids": [905]],
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 400.0],
            ["op": "content", "id": 5, "w": 780.0, "h": 400.0],
        ], segments: [segmented(11, [12])]))
        XCTAssertNil(hatch(), "no vertical scroller on route initially")

        // Append horizontal-only swipe scroller row 20 (`overflow_x: scroll`, no `overflow_y`):
        // skips nav/segment syncs, while `onlyRowFill` stays false for page geometry.
        let fill1 = wireBatch([
            ["op": "create", "id": 20, "kind": "scroll", "style": ["overflow_x": "scroll"]],
            ["op": "create", "id": 21, "kind": "text", "props": ["text": "Swipe 1"]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "children", "id": 5, "ids": [10, 20]],
            ["op": "frame", "id": 20, "x": 390.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "content", "id": 20, "w": 600.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 1170.0, "h": 400.0],
        ])
        XCTAssertTrue(p.classifyListRows(fill1).rowsOnly, "horizontal-only swipe scroller cannot be selected by firstVerticalScroller")
        XCTAssertFalse(p.onlyRowFill(fill1), "page geometry still rejects new horizontal scrollers")
        let navBefore = p.navigationHost.syncCalls, segBefore = segHost.syncCount, menuBefore = p.menus.kept.syncCount
        p.apply(fill1)
        p.apply(wireBatch([
            ["op": "create", "id": 30, "kind": "scroll", "style": ["overflow_x": "scroll"]],
            ["op": "create", "id": 31, "kind": "text", "props": ["text": "Swipe 2"]],
            ["op": "children", "id": 30, "ids": [31]],
            ["op": "children", "id": 5, "ids": [10, 20, 30]],
            ["op": "frame", "id": 30, "x": 780.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "content", "id": 30, "w": 600.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 1560.0, "h": 400.0],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "appending horizontal-only swipe scrollers skips nav sync")
        XCTAssertEqual(segHost.syncCount, segBefore, "appending horizontal-only swipe scrollers skips segment sync")
        XCTAssertEqual(p.menus.kept.syncCount, menuBefore, "appending horizontal-only swipe scrollers skips menu sync")
        XCTAssertNil(hatch())

        // A textarea's editor scrolls itself (`NodeView.syncScroll`): a row that is one with
        // `overflow-y: auto`, or restyled to `scroll`, gives the search no candidate.
        p.apply(wireBatch([
            ["op": "create", "id": 40, "kind": "textarea", "props": ["value": "notes"], "style": ["overflow_y": "auto"]],
            ["op": "children", "id": 5, "ids": [10, 20, 30, 40]],
            ["op": "frame", "id": 40, "x": 1170.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 1950.0, "h": 400.0],
        ]))
        p.apply(wireBatch([["op": "style", "id": 40, "style": ["overflow_y": "scroll"]]]))
        XCTAssertNil(p.views[40]?.scrollView, "a textarea makes no scroll view of its own")
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "a textarea row skips nav sync")
        XCTAssertEqual(segHost.syncCount, segBefore, "a textarea row skips segment sync")

        // Giving row 30 `overflow_y: scroll` makes it vertically scrollable and must sync navigation.
        p.apply(wireBatch([["op": "style", "id": 30, "style": ["overflow_y": "scroll"]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "styling horizontal row to overflow_y: scroll must sync nav")
        let scroll30 = try XCTUnwrap(p.views[30]?.scrollView)
        waitFor("route selects newly vertical scroller 30") { hatch() == ObjectIdentifier(scroll30) }
    }

    /// Presenting custom (`MenuButton`) and native (`NativeButtonIOS`) pull-downs are tracked
    /// from presentation, dismissal and removal callbacks so `needsBatchSync` answers in O(1)
    /// even with 150 closed pull-down invokers on the page.
    func testPresentingPullDownTracksInConstantTimeAcrossOpenCloseAndRemoval() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        let (session, window) = hostedSession("pulldown-o1-tracking")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter

        var ops: [[String: Any]] = [
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 15, "kind": "view", "props": ["id": "row-menu", "popover": "auto", "accessibilityRole": "menu"]],
            // Native pull-down in row 10 beside custom pull-down 11.
            ["op": "create", "id": 18, "kind": "control", "handlers": ["press"],
             "props": ["type": "button", "accessibilityLabel": "Native", "popovertarget": "row-menu"],
             "style": ["appearance": "auto"]],
        ] + labelButton(11, textID: 12, "Custom", props: ["popovertarget": "row-menu"])
          + labelButton(16, textID: 17, "Copy", props: ["popovertarget": "row-menu", "popovertargetaction": "hide"], handlers: ["press"])
          + plainRow(20, textID: 21, "Row 1", y: 44.0)
        var rootKids = [5]
        for n in 0..<150 {
            let popID = 1000 + n * 2, invID = popID + 1
            rootKids += [popID, invID]
            ops += [
                ["op": "create", "id": popID, "kind": "view", "props": ["id": "idle-\(n)", "popover": "auto", "accessibilityRole": "menu"]],
                ["op": "create", "id": invID, "kind": "button", "props": ["popovertarget": "idle-\(n)"]],
            ]
        }
        ops += [
            ["op": "children", "id": 15, "ids": [16]],
            ["op": "children", "id": 10, "ids": [11, 18, 15]],
            ["op": "children", "id": 5, "ids": [10, 20]],
            ["op": "children", "id": 1, "ids": rootKids],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 390.0, "h": 800.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 100.0, "h": 44.0],
            ["op": "frame", "id": 18, "x": 110.0, "y": 0.0, "w": 100.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1200.0],
        ]
        p.apply(wireBatch(ops))

        // Settled with 150 closed pull-downs: tracking table is empty, needsBatchSync is false.
        XCTAssertNil(p.menus.kept.presentingPullDowns.anyObject)
        XCTAssertFalse(p.menus.needsBatchSync)

        // 1. Custom `MenuButton`: configuration, display, fill sync, dismissal, and drop cleanup.
        let custom = try XCTUnwrap(p.views[11]?.subviews.compactMap { $0 as? MenuButton }.first)
        let customIx = try XCTUnwrap(custom.contextMenuInteraction)
        let customCfg = try XCTUnwrap(custom.contextMenuInteraction(customIx, configurationForMenuAtLocation: .zero))
        XCTAssertTrue(p.menus.kept.presentingPullDowns.contains(custom))
        XCTAssertTrue(p.menus.needsBatchSync)
        custom.contextMenuInteraction(customIx, willDisplayMenuFor: customCfg, animator: nil)
        var menusBefore = p.menus.kept.syncCount
        p.apply(wireBatch(plainRow(30, textID: 31, "Row 2", y: 88.0) + [
            ["op": "children", "id": 5, "ids": [10, 20, 30]],
            ["op": "content", "id": 5, "w": 390.0, "h": 1300.0],
        ]))
        XCTAssertEqual(p.menus.kept.syncCount, menusBefore + 1, "presenting custom pull-down syncs menus on fill")
        custom.contextMenuInteraction(customIx, willEndFor: customCfg, animator: nil)
        XCTAssertNil(p.menus.kept.presentingPullDowns.anyObject)
        XCTAssertFalse(p.menus.needsBatchSync)
        menusBefore = p.menus.kept.syncCount
        p.apply(wireBatch(plainRow(40, textID: 41, "Row 3", y: 132.0) + [
            ["op": "children", "id": 5, "ids": [10, 20, 30, 40]],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ]))
        XCTAssertEqual(p.menus.kept.syncCount, menusBefore, "dismissed custom pull-down skips menu sync on fill")

        // Open custom pull-down then drop overlay while presenting: tracking clears immediately.
        let customCfg2 = try XCTUnwrap(custom.contextMenuInteraction(customIx, configurationForMenuAtLocation: .zero))
        custom.contextMenuInteraction(customIx, willDisplayMenuFor: customCfg2, animator: nil)
        XCTAssertTrue(p.menus.kept.presentingPullDowns.contains(custom))
        p.menus.dropOverlay(11)
        XCTAssertNil(p.menus.kept.presentingPullDowns.anyObject)
        XCTAssertFalse(p.menus.needsBatchSync)

        // 2. Native `NativeButtonIOS`: configuration, display, fill sync, dismissal, and removal cleanup.
        let native = try XCTUnwrap(p.controls.controls[18] as? NativeButtonIOS)
        let nativeIx = try XCTUnwrap(native.contextMenuInteraction)
        let nativeCfg = try XCTUnwrap(native.contextMenuInteraction(nativeIx, configurationForMenuAtLocation: .zero))
        XCTAssertTrue(p.menus.kept.presentingPullDowns.contains(native))
        XCTAssertTrue(p.menus.needsBatchSync)
        native.contextMenuInteraction(nativeIx, willDisplayMenuFor: nativeCfg, animator: nil)
        menusBefore = p.menus.kept.syncCount
        p.apply(wireBatch(plainRow(50, textID: 51, "Row 4", y: 176.0) + [
            ["op": "children", "id": 5, "ids": [10, 20, 30, 40, 50]],
            ["op": "content", "id": 5, "w": 390.0, "h": 1500.0],
        ]))
        XCTAssertEqual(p.menus.kept.syncCount, menusBefore + 1, "presenting native pull-down syncs menus on fill")
        native.contextMenuInteraction(nativeIx, willEndFor: nativeCfg, animator: nil)
        XCTAssertNil(p.menus.kept.presentingPullDowns.anyObject)
        XCTAssertFalse(p.menus.needsBatchSync)
        menusBefore = p.menus.kept.syncCount
        p.apply(wireBatch(plainRow(60, textID: 61, "Row 5", y: 220.0) + [
            ["op": "children", "id": 5, "ids": [10, 20, 30, 40, 50, 60]],
            ["op": "content", "id": 5, "w": 390.0, "h": 1600.0],
        ]))
        XCTAssertEqual(p.menus.kept.syncCount, menusBefore, "dismissed native pull-down skips menu sync on fill")

        // Open native pull-down then remove from window via destroy: tracking clears immediately.
        let nativeCfg2 = try XCTUnwrap(native.contextMenuInteraction(nativeIx, configurationForMenuAtLocation: .zero))
        native.contextMenuInteraction(nativeIx, willDisplayMenuFor: nativeCfg2, animator: nil)
        XCTAssertTrue(p.menus.kept.presentingPullDowns.contains(native))
        p.apply(wireBatch([["op": "children", "id": 10, "ids": [11, 15]], ["op": "destroy", "id": 18]]))
        XCTAssertNil(p.menus.kept.presentingPullDowns.anyObject)
        XCTAssertFalse(p.menus.needsBatchSync)
    }

    /// A retired row's native pull-down parks with its menu. A plain `press` button of the same shape,
    /// filled in a later batch below the menu row, skips `MenuHost.sync`; adopting the parked button
    /// ends its menu, so the new button fires its press rather than opening the old row's menu.
    func testRecycledNativePullDownButtonClearsMenuWhenAdoptedForPlainPressRow() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        let (session, window) = hostedSession("recycled-pulldown-plain-press")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        p.buttonFace = { _ in var f = ButtonFace(); f.title = "Action"; return f }

        func row(_ id: Int) -> [String: Any] { ["view": id, "root": id, "epoch": 1] }
        func buttonRow(_ id: Int, buttonID: Int, y: Double, popoverTarget: String?) -> [[String: Any]] {
            var props: [String: Any] = ["type": "button", "accessibilityLabel": "Row \(id)"]
            if let popoverTarget { props["popovertarget"] = popoverTarget }
            return [
                ["op": "create", "id": id, "kind": "view"],
                ["op": "create", "id": buttonID, "kind": "control", "handlers": ["press"],
                 "props": props, "style": ["appearance": "auto"]],
                ["op": "children", "id": id, "ids": [buttonID]],
                ["op": "frame", "id": id, "x": 0.0, "y": y, "w": 390.0, "h": 48.0],
                ["op": "frame", "id": buttonID, "x": 16.0, "y": 4.0, "w": 120.0, "h": 40.0],
            ]
        }

        // Row 0 (10) keeps a menu in the list; row 1 (20) holds a native pull-down button (21).
        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1, rows: [row(10), row(20)])]],
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 15, "kind": "view", "props": ["id": "row-menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(11, textID: 12, "Menu", props: ["popovertarget": "row-menu"])
          + labelButton(16, textID: 17, "Delete", props: ["popovertarget": "row-menu", "popovertargetaction": "hide"], handlers: ["press"])
          + buttonRow(20, buttonID: 21, y: 48.0, popoverTarget: "row-menu") + [
            ["op": "children", "id": 15, "ids": [16]],
            ["op": "children", "id": 10, "ids": [11, 15]],
            ["op": "children", "id": 5, "ids": [10, 20]],
            ["op": "children", "id": 1, "ids": [5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 390.0, "h": 800.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 48.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1200.0],
        ]))
        let parkedButton = try XCTUnwrap(p.controls.controls[21] as? NativeButtonIOS)
        let row20 = try XCTUnwrap(p.views[20])
        XCTAssertNotNil(parkedButton.menu)
        XCTAssertTrue(parkedButton.showsMenuAsPrimaryAction)

        // Retire row 20: its view parks with its NativeButtonIOS.
        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 2, rows: [row(10)])]],
            ["op": "destroy", "id": 20],
            ["op": "destroy", "id": 21],
            ["op": "children", "id": 5, "ids": [10]],
        ]))
        XCTAssertTrue(p.pool.isParked(row20), "retired row parks with its NativeButtonIOS")

        // In a later batch, fill row 30 of the same shape with a plain press button (no menu target).
        let takesBefore = p.pool.takes, menusBefore = p.menus.kept.syncCount
        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 3, rows: [row(10), row(30)])]],
        ] + buttonRow(30, buttonID: 31, y: 48.0, popoverTarget: nil) + [
            ["op": "children", "id": 5, "ids": [10, 30]],
            ["op": "content", "id": 5, "w": 390.0, "h": 1248.0],
        ]))
        XCTAssertEqual(p.pool.takes, takesBefore + 1, "plain row reuses the parked row")
        let adopted = try XCTUnwrap(p.controls.controls[31] as? NativeButtonIOS)
        XCTAssertTrue(adopted === parkedButton, "plain button adopts the parked UIButton")
        XCTAssertEqual(p.menus.kept.syncCount, menusBefore, "plain fill skips MenuHost.sync")
        XCTAssertNil(adopted.menu, "adopted plain button must clear the retired row's menu")
        XCTAssertFalse(adopted.showsMenuAsPrimaryAction, "adopted plain button must clear showsMenuAsPrimaryAction")
        XCTAssertNil(p.menus.nativeMenus[31], "plain button must not remain registered in nativeMenus")

        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        adopted.sendActions(for: .primaryActionTriggered)
        XCTAssertEqual(pressed, [31], "tapping the adopted plain button fires its press action")
    }

    /// On a route with two sibling `<scroll overflow="visible">` wrappers each holding a vertical
    /// scroller at the same depth, `firstVerticalScroller` picks the first wrapper's scroller while
    /// both candidates remain watched for selection changes. Plain fills below the last watched row
    /// in the second wrapper (holding a radiogroup and food rows) stay rows-only and skip navigation
    /// and segment sync; hiding either scroller runs navigation sync.
    func testSiblingVisibleScrollWrappersWithSameDepthScrollersKeepSecondWrapperRowsOnly() throws {
        let (session, window) = hostedSession("sibling-visible-scroll-wrappers")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        let segHost = try XCTUnwrap(p.segments as? SegmentHost)

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "diary"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 904, "kind": "text", "props": ["semanticTag": "h1", "text": "Diary"]],
            // Two sibling `<scroll overflow="visible">` wrappers, each containing a vertical scroller at depth 3.
            ["op": "create", "id": 4, "kind": "scroll"],
            ["op": "create", "id": 14, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 140, "kind": "text", "props": ["text": "First scroller"]],
            ["op": "create", "id": 5, "kind": "scroll"],
            ["op": "create", "id": 15, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 150, "kind": "text", "props": ["text": "Second scroller"]],
            ["op": "create", "id": 16, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
        ] + labelButton(17, textID: 18, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + plainRow(20, textID: 21, "Food 0", y: 120.0) + [
            ["op": "children", "id": 14, "ids": [140]],
            ["op": "children", "id": 4, "ids": [14]],
            ["op": "children", "id": 15, "ids": [150]],
            ["op": "children", "id": 16, "ids": [17]],
            ["op": "children", "id": 5, "ids": [15, 16, 20]],
            ["op": "children", "id": 3, "ids": [904]],
            ["op": "children", "id": 2, "ids": [3, 4, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 44.0, "w": 195.0, "h": 800.0],
            ["op": "frame", "id": 14, "x": 0.0, "y": 0.0, "w": 195.0, "h": 400.0],
            ["op": "frame", "id": 5, "x": 195.0, "y": 44.0, "w": 195.0, "h": 800.0],
            ["op": "frame", "id": 15, "x": 0.0, "y": 0.0, "w": 195.0, "h": 60.0],
            ["op": "frame", "id": 16, "x": 0.0, "y": 60.0, "w": 195.0, "h": 44.0],
            ["op": "content", "id": 14, "w": 195.0, "h": 900.0],
            ["op": "content", "id": 15, "w": 195.0, "h": 400.0],
        ], segments: [segmented(16, [17])]))
        XCTAssertNil(p.views[4]?.scrollView)
        XCTAssertNil(p.views[5]?.scrollView)
        XCTAssertEqual(p.navigationHost.observation()["contentScroller"] as? Int, 14)

        // Plain fill and retire below the last watched row (16) in the second wrapper skip nav and segment sync.
        var navBefore = p.navigationHost.syncCalls, segBefore = segHost.syncCount, menuBefore = p.menus.kept.syncCount
        p.apply(wireBatch(plainRow(30, textID: 31, "Food 1", y: 164.0) + [
            ["op": "children", "id": 5, "ids": [15, 16, 20, 30]],
        ]))
        p.apply(wireBatch([
            ["op": "destroy", "id": 31],
            ["op": "destroy", "id": 30],
            ["op": "children", "id": 5, "ids": [15, 16, 20]],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "fills/retires below watched rows in second wrapper skip nav sync")
        XCTAssertEqual(segHost.syncCount, segBefore, "fills/retires in second wrapper skip segment sync")
        XCTAssertEqual(p.menus.kept.syncCount, menuBefore, "fills/retires in second wrapper skip menu sync")

        // Hiding the first wrapper's scroller runs nav sync and switches contentScroller to 15.
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "style", "id": 14, "style": ["display": "none"]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "hiding first candidate scroller runs nav sync")
        XCTAssertEqual(p.navigationHost.observation()["contentScroller"] as? Int, 15)

        // Hiding the second wrapper's scroller also runs nav sync and clears contentScroller.
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "style", "id": 15, "style": ["display": "none"]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "hiding second candidate scroller runs nav sync")
        XCTAssertTrue(p.navigationHost.observation()["contentScroller"] is NSNull)
    }
}
#endif
