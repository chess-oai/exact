#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactCollections

final class CollectionPageBandIOSTests: XCTestCase {
    func testAnAuthoredOffsetWinsAfterTheListInsetChangesInABatch() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 200)
        defer { p.onViewportFit = nil; p.reset() }
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20,
                "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 200],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 50],
            ["op": "content", "id": 1, "w": 300, "h": 1000]
        ]))
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        scroll.contentInsetAdjustmentBehavior = .always
        XCTAssertTrue(p.listHost.owns(1))
        XCTAssertEqual(scroll.contentOffset.y + node.scrollTopInset(scroll), 0, accuracy: 0.5)
        var nested = 0
        p.onViewportFit = {
            XCTAssertTrue(p.applying)
            scroll.contentInset.top = 40
            p.afterBatch {
                nested += 1
                XCTAssertFalse(p.applying)
                XCTAssertEqual(scroll.contentOffset.y + node.scrollTopInset(scroll), 100, accuracy: 0.5,
                               "closing work sees the authored offset after collection finalization")
                p.apply(wireBatch([["op": "props", "id": 2, "set": ["testId": "nested-row"]]]))
            }
        }
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["viewportFit": "cover", "scrollTop": "100"]]]))
        XCTAssertEqual(nested, 1)
        XCTAssertEqual(scroll.adjustedContentInset.top, 40)
        XCTAssertEqual(scroll.contentOffset.y + node.scrollTopInset(scroll), 100, accuracy: 0.5)
    }

    /// A batch that moves a list out from under a safe area, and one that moves it back, read its new insets as they
    /// end (`batchPortInsets` lays the list out to read them; nothing else lays it out before the asserts), and the list keeps
    /// its `scrollTop` through both.
    func testABatchThatMovesAListOutFromUnderASafeAreaReadsItsNewInsets() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.additionalSafeAreaInsets.top = 100
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer { p.reset(); window.isHidden = true }
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20,
                "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 400],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 50],
            ["op": "content", "id": 1, "w": 300, "h": 1000]
        ]))
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        scroll.contentInsetAdjustmentBehavior = .always
        window.layoutIfNeeded()
        // The 100 points add to a top safe area the window has from its device
        let safeTop = host.view.safeAreaInsets.top
        XCTAssertGreaterThanOrEqual(safeTop, 100)
        XCTAssertEqual(scroll.adjustedContentInset.top, safeTop, "the list starts under the safe area")
        scroll.contentOffset.y = 200
        window.layoutIfNeeded()
        func scrollTop() -> CGFloat { scroll.contentOffset.y + node.scrollTopInset(scroll) }
        let top = scrollTop()
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0, "y": safeTop + 50, "w": 300, "h": 350 - safeTop]]))
        XCTAssertEqual(scroll.adjustedContentInset.top, 0, "out from under the safe area as the batch ends")
        XCTAssertEqual(scrollTop(), top, accuracy: 0.5)
        window.layoutIfNeeded()
        XCTAssertEqual(scrollTop(), top, accuracy: 0.5, "and through the frame's layout")
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 400]]))
        XCTAssertEqual(scroll.adjustedContentInset.top, safeTop, "back under it as the batch ends")
        XCTAssertEqual(scrollTop(), top, accuracy: 0.5)
        window.layoutIfNeeded()
        XCTAssertEqual(scrollTop(), top, accuracy: 0.5)
    }

    func testThePhysicalPortAndEveryOffsetConversionIncludeThePageBands() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 200)
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20, "totalExtent": 1000,
                "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll", "padding_top": 20]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 200],
            ["op": "frame", "id": 2, "x": 0, "y": 20, "w": 300, "h": 50],
            contentOp(1, 300, 200, padding: [20, 0, 0, 0]),
            ["op": "content", "id": 1, "w": 300, "h": 1020]
        ]))
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        reachBand(node, UIEdgeInsets(top: 60, left: 0, bottom: 30, right: 0))
        // What the list draws through is the band its reach and the writer's inset share (LLP 1123 D13's `scrollDrawnThrough`)
        XCTAssertEqual(node.scrollDrawnThrough(scroll), UIEdgeInsets(top: 60, left: 0, bottom: 30, right: 0))
        let rest = scroll.contentOffset.y
        let facts = try XCTUnwrap(p.listHost.geometry(1))
        XCTAssertEqual(facts.portMain, 290)
        XCTAssertEqual(facts.paddingStart, 80)
        XCTAssertEqual(facts.paddingEnd, 30)
        XCTAssertEqual(facts.offset, -80)
        XCTAssertEqual(p.listHost.covered(1), [60, 30], "what the runner aligns rows clear of: the bands, not the list's padding")
        p.listHost.keepStart(1, at: -80)
        XCTAssertEqual(scroll.contentOffset.y, rest)
        p.listHost.shift(1, by: 40, extent: 1000, from: -80)
        XCTAssertEqual(scroll.contentOffset.y, rest + 40)
        XCTAssertEqual(try XCTUnwrap(p.listHost.geometry(1)).offset, -40)
        p.listHost.correct(1, top: 200, extent: 1000)
        XCTAssertEqual(scroll.contentOffset.y, 220)
        XCTAssertEqual(try XCTUnwrap(p.listHost.geometry(1)).offset, 200)
        p.listHost.keepStart(1, at: 200)
        XCTAssertEqual(scroll.contentOffset.y, 220)
        p.listHost.correct(1, top: -80, extent: 1000)
        XCTAssertEqual(scroll.contentOffset.y, rest)
        p.listHost.beginBatch(wireBatch([]))
        reachBand(node, UIEdgeInsets(top: 80, left: 0, bottom: 30, right: 0), inBatch: true)
        p.listHost.endBatch()
        XCTAssertEqual(scroll.contentOffset.y, rest - 20, "a growing band keeps the content's resting place")
        XCTAssertEqual(try XCTUnwrap(p.listHost.geometry(1)).offset, -100)
        // A band that grows while another inset goes (a route pushed under
        // control bars: the bar's inset leaves as the band takes its place)
        // keeps the list at its top, the new band's.
        p.listHost.beginBatch(wireBatch([]))
        reachBand(node, UIEdgeInsets(top: 120, left: 0, bottom: 30, right: 0), inBatch: true)
        scroll.contentInset.top -= 10
        p.listHost.endBatch()
        XCTAssertEqual(scroll.contentOffset.y, -scroll.adjustedContentInset.top, "at the top, not 40 points into the list")
        XCTAssertEqual(try XCTUnwrap(p.listHost.geometry(1)).offset, -(scroll.adjustedContentInset.top + 20), "the band's inset and the list's padding before its first row")
    }

    /// A row list's reach across its axis, into a top band, is neither port nor padding, as a vertical list's side reach
    /// is (`testAVerticalListsSideReachIsNeitherPortNorPadding`): its port across is its box, and the band is an inset.
    func testARowListsReachAcrossIsNeitherPortNorPadding() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 200)
        defer { p.reset() }
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "axis": "x", "revision": 1, "scrollSequence": 0, "count": 20, "totalExtent": 2000,
                "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_x": "scroll", "overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 200],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 100, "h": 200],
            ["op": "content", "id": 1, "w": 2000, "h": 200]
        ]))
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        XCTAssertEqual(p.listHost.entries[1]?.snapshot.horizontal, true)
        reachBand(node, UIEdgeInsets(top: 60, left: 0, bottom: 0, right: 0))
        XCTAssertEqual(scroll.adjustedContentInset.top, 60, "the band's inset")
        XCTAssertEqual(try XCTUnwrap(p.listHost.geometry(1)).portCross, 200, "the reached frame less the band: the box")
        XCTAssertEqual(p.listHost.portInsets(1)?.first, 60)
    }

    func testARowListDrawsThroughItsSideReachAndAddsNoRangeForIt() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 300)
        defer { p.reset() }
        let (node, scroll) = try reachedList(in: p, axis: "x", reach: UIEdgeInsets(top: 0, left: 30, bottom: 0, right: 20))
        let facts = try XCTUnwrap(p.listHost.geometry(1))
        XCTAssertEqual(facts.portMain, 350, "the reached frame")
        XCTAssertEqual(facts.portCross, 200)
        XCTAssertEqual([facts.paddingStart, facts.paddingEnd], [30, 20], "the reach it draws through")
        XCTAssertEqual(facts.offset, -30, "at rest before the first item")
        XCTAssertEqual(p.listHost.covered(1), [30, 20])
        XCTAssertEqual(p.listHost.portInsets(1), [0, 0])
        // The content is no narrower than the box, so the reach adds no range
        p.listHost.shift(1, by: 0, extent: 100, from: nil)
        XCTAssertEqual(scroll.contentSize.width, 300)
        p.listHost.correct(1, top: 200, extent: 2000)
        XCTAssertEqual(scroll.contentOffset.x, 200)
        XCTAssertEqual(try XCTUnwrap(p.listHost.geometry(1)).offset, 200)
        p.listHost.keepStart(1, at: 100)
        XCTAssertEqual(scroll.contentOffset.x, 100)
        p.listHost.shift(1, by: 40, extent: 2000, from: 100)
        XCTAssertEqual(scroll.contentOffset.x, 140)
        XCTAssertEqual(node.scrollDrawnThrough(scroll), UIEdgeInsets(top: 0, left: 30, bottom: 0, right: 20))
    }

    func testAVerticalListsSideReachIsNeitherPortNorPadding() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 300)
        defer { p.reset() }
        _ = try reachedList(in: p, axis: "y", reach: UIEdgeInsets(top: 0, left: 30, bottom: 0, right: 0))
        let facts = try XCTUnwrap(p.listHost.geometry(1))
        XCTAssertEqual(facts.portCross, 300, "the reached frame less the whole side inset: the box")
        XCTAssertEqual(facts.cross, 300, "rows as wide as the box")
        XCTAssertEqual([facts.portMain, facts.paddingStart, facts.paddingEnd], [200, 0, 0])
        XCTAssertEqual(p.listHost.covered(1), [0, 0])
        XCTAssertEqual(p.listHost.portInsets(1), [0, 30])
    }

    /// A reopened conversation's transcript as its route first appears: the list opens at its end, then its port grows,
    /// a bar's inset comes, reach grows its frame under the bar keeping CSS `scrollTop`, and a page band takes the
    /// composer's depth at its foot. Each writer moves the offset, and each layout keeps the end from the one fact the
    /// list holds, so no frame shows its end anywhere else.
    func testAListThatOpensAtItsEndKeepsItThroughEveryWriterOfAFirstAppearance() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 900)
        defer { p.reset() }
        let (node, scroll) = try reachedList(in: p, axis: "y", reach: .zero)
        p.apply(wireBatch([["op": "content", "id": 1, "w": 300, "h": 2000], ["op": "props", "id": 1, "set": ["scrollStart": "end"]]]))
        let list = try XCTUnwrap(scroll as? ScrollView), end = { list.end(under: list.adjustedContentInset) }
        list.contentOffset.y = end()
        list.kept(under: list.adjustedContentInset)
        XCTAssertTrue(list.restsAtEnd)
        // The port grows, and its offset moves before its layout keeps the end: the move judges nothing
        list.frame.size.height += 38
        list.contentOffset.y -= 38
        list.layoutIfNeeded()
        XCTAssertEqual(list.contentOffset.y, end(), accuracy: 0.5, "the port grew")
        // A bar's inset
        list.contentInset.top += 82
        XCTAssertEqual(list.contentOffset.y, end(), accuracy: 0.5, "the bar's inset")
        // Reach under the bar, keeping CSS scrollTop, then D14's writer
        node.setReach(UIEdgeInsets(top: 44, left: 0, bottom: 0, right: 0))
        list.layoutIfNeeded()
        XCTAssertEqual(list.contentOffset.y, end(), accuracy: 0.5, "reach")
        // A page band at its foot, as the composer's
        node.setReach(UIEdgeInsets(top: 0, left: 0, bottom: 69, right: 0))
        list.layoutIfNeeded()
        XCTAssertEqual(list.contentOffset.y, end(), accuracy: 0.5, "the page band")
        // A batch whose insets changed keeps the end, not the start it began with
        p.listHost.beginBatch(wireBatch([]))
        list.contentInset.bottom += 20
        p.listHost.endBatch()
        XCTAssertEqual(list.contentOffset.y, end(), accuracy: 0.5, "the batch")
    }

    /// A reader who moved away from the end is not pulled back to it by a change of the port's geometry.
    func testAListAwayFromItsEndKeepsItsPlaceThroughAGeometryChange() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 900)
        defer { p.reset() }
        let (_, scroll) = try reachedList(in: p, axis: "y", reach: .zero)
        p.apply(wireBatch([["op": "content", "id": 1, "w": 300, "h": 2000], ["op": "props", "id": 1, "set": ["scrollStart": "end"]]]))
        let list = try XCTUnwrap(scroll as? ScrollView), end = { list.end(under: list.adjustedContentInset) }
        list.contentOffset.y = end()
        list.kept(under: list.adjustedContentInset)
        // The reader's place, 100 points up, under the geometry it was kept in
        list.contentOffset.y = end() - 100
        XCTAssertFalse(list.restsAtEnd)
        list.contentInset.top += 82
        list.frame.size.height += 40
        list.layoutIfNeeded()
        XCTAssertNotEqual(list.contentOffset.y, end(), accuracy: 0.5)
        XCTAssertFalse(list.restsAtEnd)
    }

    /// A list at its end that the runner does not follow keeps the end of the content it rested at the end of when its
    /// content grows and a page band comes in one batch: the port follows no growth of its content itself.
    func testAListAtItsEndKeepsTheEndOfTheContentItRestedAtAsItGrowsInABatch() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 900)
        defer { p.reset() }
        let (node, scroll) = try reachedList(in: p, axis: "y", reach: .zero)
        p.apply(wireBatch([["op": "content", "id": 1, "w": 300, "h": 2000], ["op": "props", "id": 1, "set": ["scrollStart": "end"]]]))
        let list = try XCTUnwrap(scroll as? ScrollView)
        list.contentOffset.y = list.end(under: list.adjustedContentInset)
        list.kept(under: list.adjustedContentInset)
        XCTAssertTrue(list.restsAtEnd)
        let footEdge = { list.contentOffset.y + list.bounds.height - list.adjustedContentInset.bottom }
        let edge = footEdge()
        // The body's `content` op, as the presenter applies it, then the band
        p.listHost.beginBatch(wireBatch([]))
        node.content.height += 500
        node.fitScroll()
        XCTAssertEqual(list.contentSize.height, 2500)
        reachBand(node, UIEdgeInsets(top: 0, left: 0, bottom: 69, right: 0))
        XCTAssertEqual(footEdge(), edge, accuracy: 0.5, "the band")
        p.listHost.endBatch()
        XCTAssertEqual(footEdge(), edge, accuracy: 0.5, "the batch")
        XCTAssertFalse(list.restsAtEnd, "the grown content's end is not where it rests")
    }

    /// A reader 30 points up is not taken for one at the end as the port shrinks and a writer raises its offset (reach
    /// going under a bar, its `scrollTop` kept) before a layout records the new geometry.
    func testAReaderAwayFromTheEndStaysAwayAsThePortShrinksUnderAWriter() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 900)
        defer { p.reset() }
        let (_, scroll) = try reachedList(in: p, axis: "y", reach: .zero)
        p.apply(wireBatch([["op": "content", "id": 1, "w": 300, "h": 2000], ["op": "props", "id": 1, "set": ["scrollStart": "end"]]]))
        let list = try XCTUnwrap(scroll as? ScrollView), end = { list.end(under: list.adjustedContentInset) }
        list.contentOffset.y = end()
        list.kept(under: list.adjustedContentInset)
        list.contentOffset.y = end() - 30
        XCTAssertFalse(list.restsAtEnd)
        // The frame first, then the offset, as `reachScroll` writes them: 14 points past the end under the old geometry
        list.frame = list.frame.inset(by: UIEdgeInsets(top: 44, left: 0, bottom: 0, right: 0))
        list.contentOffset.y += 44
        list.layoutIfNeeded()
        XCTAssertFalse(list.restsAtEnd, "not taken for a reader at the end")
        XCTAssertEqual(end() - list.contentOffset.y, 30, accuracy: 0.5, "not pulled to the end")
    }

    /// A pooled scroll view goes to another list without the end it held or the geometry it kept, and judges the next
    /// list's end from that list's own geometry.
    func testARecycledScrollViewForgetsItsEndAndJudgesTheNextListsOwn() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 900)
        defer { p.reset() }
        let (node, scroll) = try reachedList(in: p, axis: "y", reach: .zero)
        p.apply(wireBatch([["op": "content", "id": 1, "w": 300, "h": 2000], ["op": "props", "id": 1, "set": ["scrollStart": "end"]]]))
        let list = try XCTUnwrap(scroll as? ScrollView)
        list.contentOffset.y = list.end(under: list.adjustedContentInset)
        list.kept(under: list.adjustedContentInset)
        XCTAssertTrue(list.restsAtEnd)
        node.recycleScroll()
        XCTAssertNil(list.endContent)
        // The next list is shorter and its port taller, and its end is written before any layout: its first scroll
        // judges under that geometry
        list.frame.size.height += 100
        node.content.height = 1000
        node.fitScroll()
        list.contentOffset.y = list.end(under: list.adjustedContentInset)
        XCTAssertEqual(list.endContent, 1000)
    }

    /// A list that stops following its end keeps its offset through a geometry change, and the end it held goes with it.
    func testAListThatStopsFollowingItsEndKeepsItsOffsetThroughAGeometryChange() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 900)
        defer { p.reset() }
        let (_, scroll) = try reachedList(in: p, axis: "y", reach: .zero)
        p.apply(wireBatch([["op": "content", "id": 1, "w": 300, "h": 2000], ["op": "props", "id": 1, "set": ["scrollFollowEnd": "true"]]]))
        let list = try XCTUnwrap(scroll as? ScrollView)
        list.contentOffset.y = list.end(under: list.adjustedContentInset)
        list.kept(under: list.adjustedContentInset)
        XCTAssertTrue(list.restsAtEnd)
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["scrollFollowEnd": "false"]]]))
        let offset = list.contentOffset.y
        list.contentInset.bottom += 20
        list.layoutIfNeeded()
        XCTAssertEqual(list.contentOffset.y, offset, accuracy: 0.5)
        XCTAssertNil(list.endContent)
    }

    /// A list 50 points up whose content shrinks by 50 rests at its end with no scroll, and keeps it as a band comes.
    func testAListWhoseContentShrinksToItsOffsetKeepsItsEnd() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 900)
        defer { p.reset() }
        let (node, scroll) = try reachedList(in: p, axis: "y", reach: .zero)
        p.apply(wireBatch([["op": "content", "id": 1, "w": 300, "h": 2000], ["op": "props", "id": 1, "set": ["scrollFollowEnd": "true"]]]))
        let list = try XCTUnwrap(scroll as? ScrollView), end = { list.end(under: list.adjustedContentInset) }
        list.contentOffset.y = end()
        list.kept(under: list.adjustedContentInset)
        list.contentOffset.y = end() - 50
        XCTAssertFalse(list.restsAtEnd)
        node.content.height -= 50
        node.fitScroll()
        XCTAssertTrue(list.restsAtEnd, "the shrunk content's end is where it rests")
        node.setReach(UIEdgeInsets(top: 0, left: 0, bottom: 69, right: 0))
        list.layoutIfNeeded()
        XCTAssertEqual(list.contentOffset.y, end(), accuracy: 0.5)
    }

    /// A list at rest at its start keeps it as a bar's inset grows in a reaction a layout ran before.
    func testAListAtItsStartKeepsItThroughADeferredInsetReaction() throws {
        guard #available(iOS 17.4, *) else { throw XCTSkip("before iOS 17.4 nothing tells UIKit's scroll animation from rest") }
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 900)
        defer { p.reset() }
        let (_, scroll) = try reachedList(in: p, axis: "y", reach: .zero)
        p.apply(wireBatch([["op": "content", "id": 1, "w": 300, "h": 2000]]))
        let list = try XCTUnwrap(scroll as? ScrollView)
        list.contentInset.top = 20
        list.contentOffset.y = -list.adjustedContentInset.top
        list.kept(under: list.adjustedContentInset)
        SafeAreaSteps.stepping {
            list.contentInset.top += 30
            list.layoutIfNeeded()
        }
        XCTAssertEqual(list.contentOffset.y, -list.adjustedContentInset.top, accuracy: 0.5, "it stays at its start under the grown bar")
    }

    /// Fixed-region coverage in a top-reached windowed list reads `laidOutContentBox().minY` so lead and trail
    /// spans stay in zero-origin scroll coordinates (LLP 1123 D13, D14).
    func testFixedSpansUseScrollContentCoordinatesUnderTopReach() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        defer { p.reset() }
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 10,
                "totalExtent": 1000, "rows": [],
                "fixed": [["view": 10, "roots": [2], "epoch": 1, "size": 300.0],
                          ["view": 11, "roots": [], "epoch": 1, "size": 0.0]],
                "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll", "padding_top": 20]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 60.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 20.0, "w": 300.0, "h": 300.0],
            contentOp(1, 300, 200, padding: [20, 0, 0, 0]),
            ["op": "content", "id": 1, "w": 300.0, "h": 1020.0],
        ]))
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        reachBand(node, UIEdgeInsets(top: 60, left: 0, bottom: 0, right: 0))
        XCTAssertEqual(node.laidOutOrigin.y, 60, accuracy: 0.5, "top reach shifts laidOutOrigin.y by 60")
        // Re-commit snapshot with `laidOutOrigin.y == 60` so `CollectionRecords` builds fixed spans from
        // `laidOutContentBox().minY` (20), giving lead span 20...320.
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 2, "scrollSequence": 0, "count": 10,
                "totalExtent": 1000, "rows": [],
                "fixed": [["view": 10, "roots": [2], "epoch": 1, "size": 300.0],
                          ["view": 11, "roots": [], "epoch": 1, "size": 0.0]],
                "correction": NSNull()]]],
        ]))
        scroll.contentOffset.y = 60 // port = 60...320, covered by 20...320
        XCTAssertTrue(p.listHost.covers(1), "lead fixed span covers port 60...320")
        scroll.contentOffset.y = 80 // port = 80...340, past lead end 320 (would wrongly read covered if shifted to 80...380)
        XCTAssertFalse(p.listHost.covers(1), "lead fixed span ends at 320 rather than being shifted by laidOutOrigin.y")

        // Trail fixed span of 300 in 1000 extent spans (20 + 700)...(20 + 1000) = 720...1020.
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 3, "scrollSequence": 0, "count": 10,
                "totalExtent": 1000, "rows": [],
                "fixed": [["view": 10, "roots": [], "epoch": 1, "size": 0.0],
                          ["view": 11, "roots": [2], "epoch": 1, "size": 300.0]],
                "correction": NSNull()]]],
        ]))
        scroll.contentOffset.y = 720 // port = 720...980, covered by 720...1020 (would miss 720...780 if shifted to 780...1080)
        XCTAssertTrue(p.listHost.covers(1), "trail fixed span covers port 720...980 without laidOutOrigin.y shift")
        scroll.contentOffset.y = 700 // port = 700...960, starts before trail 720
        XCTAssertFalse(p.listHost.covers(1), "trail fixed span begins at 720")
    }

    /// Driving real `scrollTerms` (`ScrollInsetsIOS.write` and `ScrollInsetsIOS.release`) on a windowed list inside a
    /// batch keeps `CollectionHost`'s `batchStart` current across `keepStart`, row-height `shift`, layout-triggered
    /// rewrites inside `batchPortInsets`, and smooth correction targets through `release` (LLP 1123 D13, D14).
    func testScrollInsetsWriterUpdatesCollectionBatchStartAcrossKeepStartAndShift() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer { p.reset(); window.isHidden = true }

        func termsOp(reach: Double, reserved: Double?) -> [String: Any] {
            ["op": "scrollTerms", "id": 1, "scrollTerms": [
                "reach": [reach, 0.0, 0.0, 0.0],
                "reserved": [reserved as Any? ?? NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0.0, 0.0, 0.0, 0.0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
            ]]
        }

        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20,
                "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll", "padding_top": 20]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 60.0, "w": 300.0, "h": 240.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 20.0, "w": 300.0, "h": 50.0],
            contentOp(1, 300, 240, padding: [20, 0, 0, 0]),
            ["op": "content", "id": 1, "w": 300.0, "h": 1020.0],
            termsOp(reach: 60, reserved: 60),
        ]))
        let node = try XCTUnwrap(p.views[1]), row = try XCTUnwrap(p.views[2]), scroll = try XCTUnwrap(node.scroll)
        let rowTop = { row.convert(row.bounds, to: host.view).minY }
        XCTAssertEqual(scroll.adjustedContentInset.top, 60, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.y, -60, accuracy: 0.5)
        XCTAssertEqual(rowTop(), 80, accuracy: 0.5, "first row rests below the 60 pt reservation and 20 pt padding")

        // 1. Growing reach (60 -> 80) and reserved inset (60 -> 90) inside one batch changes `portInsets` (0 -> 10)
        // and runs `keepStart` in `endBatch`.
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": 0.0, "y": 80.0, "w": 300.0, "h": 220.0],
            contentOp(1, 300, 220, padding: [20, 0, 0, 0]),
            termsOp(reach: 80, reserved: 90),
        ]))
        XCTAssertEqual(scroll.adjustedContentInset.top, 90, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.y, -90, accuracy: 0.5, "keepStart keeps scrollTop 0 under the 90 pt reservation")
        XCTAssertEqual(rowTop(), 110, accuracy: 0.5, "first row stays clear of the grown reservation and padding")
        XCTAssertEqual(try XCTUnwrap(p.listHost.geometry(1)).offset, -100, accuracy: 0.5)

        // 2. Growing reach (80 -> 100) and reserved inset (90 -> 110) in a batch with a +40 row-height shift keeps
        // `portInsets` constant (10 -> 10) and runs `shift(..., from: batchStart)`.
        let seq = p.listHost.entries[1]?.cursor.sequence ?? 0
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 2, "scrollSequence": seq, "count": 20,
                "totalExtent": 1040, "rows": [["view": 2, "root": 2, "epoch": 1]],
                "correction": ["scrollSequence": seq, "from": -100.0, "offset": -60.0] as [String: Any]]]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 100.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 60.0, "w": 300.0, "h": 50.0],
            contentOp(1, 300, 200, padding: [20, 0, 0, 0]),
            ["op": "content", "id": 1, "w": 300.0, "h": 1060.0],
            termsOp(reach: 100, reserved: 110),
        ]))
        XCTAssertEqual(scroll.adjustedContentInset.top, 110, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.y, -70, accuracy: 0.5, "shift moves +40 from the updated resting start (-110 -> -70)")
        XCTAssertEqual(rowTop(), 130, accuracy: 0.5, "anchored row shifted +40 in content stays clear of the 110 pt reservation and 20 pt padding")
        XCTAssertEqual(try XCTUnwrap(p.listHost.geometry(1)).offset, -80, accuracy: 0.5)

        // 3. A layout-triggered `rewrite?()` inside `endBatch`'s `batchPortInsets` updates `batchStart` before
        // `keepStart` reads it (`Collection.swift` reads `batchPortInsets` before `entry.batchStart`).
        host.view.ordinaryBand = UIEdgeInsets(top: 60, left: 0, bottom: 0, right: 0)
        defer { host.view.ordinaryBand = nil }
        p.apply(wireBatch([
            ["op": "style", "id": 1, "style": ["overflow_y": "scroll", "padding_top": 20, "scroll_inset_adjustment": "never"]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 80.0, "w": 300.0, "h": 220.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 20.0, "w": 300.0, "h": 50.0],
            contentOp(1, 300, 220, padding: [20, 0, 0, 0]),
            termsOp(reach: 60, reserved: nil),
        ]))
        scroll.contentOffset.y = -scroll.adjustedContentInset.top
        XCTAssertEqual(scroll.adjustedContentInset.top, 40, accuracy: 0.5)
        host.view.ordinaryBand = UIEdgeInsets(top: 110, left: 0, bottom: 0, right: 0)
        p.listHost.beginBatch(wireBatch([]))
        node.setReach(UIEdgeInsets(top: 80, left: 0, bottom: 0, right: 0))
        scroll.scheduleRewrite()
        node.setNeedsLayout()
        p.listHost.endBatch()
        XCTAssertEqual(scroll.adjustedContentInset.top, 110, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.y, -110, accuracy: 0.5, "layout-driven rewrite inside batchPortInsets updates batchStart before keepStart")

        // 4. Withdrawing `scrollTerms` (`ScrollInsetsIOS.release`) inside a batch keeps CSS `scrollTop` and shifts
        // an active smooth correction's target by the released top inset.
        host.view.ordinaryBand = nil
        scroll.contentOffset.y = -70 // scrollTop = 40
        p.listHost.correct(1, top: 300, extent: 1040, smooth: true, authored: true)
        let targetBeforeRelease = try XCTUnwrap(p.listHost.animationTargets[1]?.y, "smooth correction active before release")
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            contentOp(1, 300, 300, padding: [20, 0, 0, 0]),
            ["op": "scrollTerms", "id": 1, "scrollTerms": NSNull()],
        ]))
        XCTAssertEqual(scroll.adjustedContentInset.top, 0, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.y, 40, accuracy: 0.5, "releasing D14 insets inside a batch keeps scrollTop 40")
        XCTAssertEqual(try XCTUnwrap(p.listHost.animationTargets[1]?.y), targetBeforeRelease + 110, accuracy: 0.5,
                       "releasing D14 insets shifts the smooth correction target by the released top inset")
        p.listHost.stopAnimation(1)
    }

    /// A bordered windowed list scrolled to 100 whose reach grows from 0 to 60 inside a batch triggers a nested
    /// `ScrollInsetsIOS.write` through `placePreparedScroll -> syncScrollCorner -> paddingInset.didSet`; the
    /// `portMarks` stack advances enclosing marks so `batchStart` is not double-counted (LLP 1123 D13, D14).
    func testBorderedWindowedListGrowingReachInsideBatchDoesNotDoubleCountBatchStart() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.ordinaryBand = UIEdgeInsets(top: 60, left: 0, bottom: 0, right: 0)
        defer { host.view.ordinaryBand = nil }
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer { p.reset(); window.isHidden = true }

        func termsOp(reach: Double, reserved: Double?) -> [String: Any] {
            ["op": "scrollTerms", "id": 1, "scrollTerms": [
                "reach": [reach, 0.0, 0.0, 0.0],
                "reserved": [reserved as Any? ?? NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0.0, 0.0, 0.0, 0.0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
            ]]
        }

        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20,
                "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll", "padding_top": 20, "border_width_top": 2]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 60.0, "w": 300.0, "h": 240.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 120.0, "w": 300.0, "h": 50.0],
            contentOp(1, 300, 240, padding: [20, 0, 0, 0]),
            ["op": "content", "id": 1, "w": 300.0, "h": 1020.0],
            termsOp(reach: 0, reserved: nil),
        ]))
        let node = try XCTUnwrap(p.views[1]), row = try XCTUnwrap(p.views[2]), scroll = try XCTUnwrap(node.scroll)
        let rowTop = { row.convert(row.bounds, to: host.view).minY }
        XCTAssertGreaterThan(scroll.paddingInset.top, 0, "border sets paddingInset while reach is zero")
        XCTAssertEqual(scroll.adjustedContentInset.top, 0, accuracy: 0.5)
        scroll.contentOffset.y = 100
        XCTAssertEqual(rowTop(), 80, accuracy: 0.5)

        // Growing reach 0 -> 60 with reserved 90 clears paddingInset inside prepareTermsReach/placePreparedScroll's portMark.
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": 0.0, "y": 60.0, "w": 300.0, "h": 240.0],
            contentOp(1, 300, 240, padding: [20, 0, 0, 0]),
            termsOp(reach: 60, reserved: 90),
        ]))
        XCTAssertEqual(scroll.adjustedContentInset.top, 90, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.y, 10, accuracy: 0.5, "scrollTop stays 100 rather than double-counting -60")
        XCTAssertEqual(rowTop(), 110, accuracy: 0.5, "scrolled row stays 20 pt below the 90 pt reservation")
    }

    /// A scrolled D14 windowed list with zero reach moved out from under a top safe area and back, and resized while
    /// shrinking content across a row-height shift, keeps its `scrollTop` and its visible row's place (`prepareTermsReach`
    /// opens no `portMark` when reach is unchanged; LLP 1123 D13, D14).
    func testZeroReachD14WindowedListMovingAcrossSafeAreaInBatchKeepsScrollTopAndRow() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.additionalSafeAreaInsets.top = 100
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer { p.reset(); window.isHidden = true }
        let zeroTerms: [String: Any] = [
            "reach": [0.0, 0.0, 0.0, 0.0],
            "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
            "keyboard": [0.0, 0.0, 0.0, 0.0],
            "bandReaches": [true, true, true, true],
            "container": [true, true, true, true],
        ]
        let rowY: CGFloat = 400
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20,
                "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": Double(rowY), "w": 300.0, "h": 50.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 1000.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": zeroTerms],
        ]))
        let node = try XCTUnwrap(p.views[1]), row = try XCTUnwrap(p.views[2]), scroll = try XCTUnwrap(node.scroll)
        window.layoutIfNeeded()
        let safeTop = host.view.safeAreaInsets.top
        XCTAssertGreaterThanOrEqual(safeTop, 100)
        XCTAssertEqual(scroll.adjustedContentInset.top, safeTop, accuracy: 0.5, "the zero-reach D14 list starts under the safe area")
        scroll.contentOffset.y = 200
        window.layoutIfNeeded()
        func scrollTop() -> CGFloat { scroll.contentOffset.y + node.scrollTopInset(scroll) }
        func rowInHost() -> CGFloat { row.convert(row.bounds, to: host.view).minY }
        let top = scrollTop()
        XCTAssertEqual(rowInHost(), rowY - 200, accuracy: 0.5)

        let outY = safeTop + 50
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0.0, "y": Double(outY), "w": 300.0, "h": Double(400 - outY)]]))
        XCTAssertEqual(scroll.adjustedContentInset.top, 0, accuracy: 0.5, "out from under the safe area as the batch ends")
        XCTAssertEqual(scrollTop(), top, accuracy: 0.5, "scrollTop is preserved moving out from under the safe area")
        XCTAssertEqual(rowInHost(), outY + (rowY - top), accuracy: 0.5, "visible row keeps its offset from the list's top")
        window.layoutIfNeeded()
        XCTAssertEqual(scrollTop(), top, accuracy: 0.5)

        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0]]))
        XCTAssertEqual(scroll.adjustedContentInset.top, safeTop, accuracy: 0.5, "back under the safe area as the batch ends")
        XCTAssertEqual(scrollTop(), top, accuracy: 0.5, "scrollTop is preserved moving back under the safe area")
        XCTAssertEqual(rowInHost(), rowY - 200, accuracy: 0.5, "visible row returns to its original place in host.view")
        window.layoutIfNeeded()
        XCTAssertEqual(scrollTop(), top, accuracy: 0.5)

        // With reach still zero (`reachMoved == false`), resizing `frame` and shrinking `content` with a row-height
        // shift clamps `contentOffset.y` transiently inside `placePreparedScroll -> fitScroll()`. Because `reachMoved`
        // is false, `prepareTermsReach` opens no `portMark` and `entry.batchStart` stays uncorrupted for `shift`.
        p.apply(wireBatch([["op": "frame", "id": 2, "x": 0.0, "y": 620.0, "w": 300.0, "h": 50.0]]))
        scroll.contentOffset.y = 500
        let beforeShiftTop = scrollTop()
        let beforeShiftRow = rowInHost()
        let seq = p.listHost.entries[1]?.cursor.sequence ?? 0
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 2, "scrollSequence": seq, "count": 20,
                "totalExtent": 800, "rows": [["view": 2, "root": 2, "epoch": 1]],
                "correction": ["scrollSequence": seq, "from": Double(beforeShiftTop), "offset": Double(beforeShiftTop - 200)] as [String: Any]]]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 420.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 420.0, "w": 300.0, "h": 50.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 800.0],
        ]))
        XCTAssertEqual(scrollTop(), beforeShiftTop - 200, accuracy: 0.5,
                       "unchanged reach does not corrupt batchStart when fitScroll clamps contentOffset before shift")
        XCTAssertEqual(rowInHost(), beforeShiftRow, accuracy: 0.5,
                       "anchored row stays motionless in host.view across the -200 shift")
    }

    /// A `ScrollInsetsIOS.write` outside a batch whose feedback batch grows reach and reservation runs once stepping
    /// settles and keeps the feedback batch's `batchStart` current (LLP 1123 D13, D14).
    func testReentrantCollectionBatchInsideScrollInsetsWriteKeepsBatchStartCurrent() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer { p.listHost.onFeedback = nil; p.reset(); window.isHidden = true }

        func termsOp(reach: Double, reserved: Double?) -> [String: Any] {
            ["op": "scrollTerms", "id": 1, "scrollTerms": [
                "reach": [reach, 0.0, 0.0, 0.0],
                "reserved": [reserved as Any? ?? NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0.0, 0.0, 0.0, 0.0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
            ]]
        }

        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20,
                "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll", "padding_top": 20]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 60.0, "w": 300.0, "h": 240.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 120.0, "w": 300.0, "h": 50.0],
            contentOp(1, 300, 240, padding: [20, 0, 0, 0]),
            ["op": "content", "id": 1, "w": 300.0, "h": 1020.0],
            termsOp(reach: 60, reserved: 60),
        ]))
        let node = try XCTUnwrap(p.views[1]), row = try XCTUnwrap(p.views[2]), scroll = try XCTUnwrap(node.scroll)
        scroll.contentOffset.y = 40 // scrollTop = 100 under 60 pt reservation
        XCTAssertEqual(row.convert(row.bounds, to: host.view).minY, 80, accuracy: 0.5)

        var fired = 0
        p.listHost.entries[1]?.lastFacts = nil
        p.listHost.onFeedback = { _ in
            guard fired == 0 else { return }
            fired += 1
            p.apply(wireBatch([
                ["op": "frame", "id": 1, "x": 0.0, "y": 80.0, "w": 300.0, "h": 220.0],
                contentOp(1, 300, 220, padding: [20, 0, 0, 0]),
                termsOp(reach: 80, reserved: 100),
            ]))
        }

        // Write outside a batch so the offset write triggers collection feedback applying a follow-up batch.
        ScrollInsetsIOS.write(scroll, in: host.view,
                              terms: .init(reach: [60, 0, 0, 0], reserved: [70, nil, nil, nil],
                                           bandReaches: [true, true, true, true], container: [true, true, true, true]),
                              rows: .init())
        XCTAssertEqual(fired, 1, "outer write synchronously triggered collection feedback and nested batch")
        XCTAssertEqual(scroll.adjustedContentInset.top, 100, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.y, 0, accuracy: 0.5, "nested batch keeps scrollTop 100 under 100 pt reservation")
        XCTAssertEqual(row.convert(row.bounds, to: host.view).minY, 120, accuracy: 0.5, "scrolled row stays 20 pt below the 100 pt reservation")
    }

    /// A keyboard inset on a route's page viewport moves no port of the list that is the route's node: the list scrolls
    /// in its own scroll view, which the write leaves where it is, so where a batch finds the list stays put.
    func testAnInsetOnARoutesPageViewportMovesNoPortOfItsList() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        let p = Presenter(), page = Viewport(frame: host.view.bounds)
        host.view.addSubview(page)
        page.addSubview(p.viewport)
        p.viewport.frame = page.bounds
        defer { p.reset(); window.isHidden = true }
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20,
                "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 50.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 1000.0],
        ]))
        let node = try XCTUnwrap(p.views[1]), entry = try XCTUnwrap(p.listHost.entries[1])
        page.documentNode = node
        page.contentInsetAdjustmentBehavior = .never
        page.contentSize = CGSize(width: 300, height: 2000)
        page.contentOffset.y = 300
        entry.batchStart = 0 // a batch is under way
        let list = try XCTUnwrap(node.scroll), offset = list.contentOffset
        // The keyboard rises over the viewport, then goes
        for amount: CGFloat in [200, 0] {
            ScrollInsetsIOS.writeImplicitKeyboard(page, in: host.view, amount: amount)
            XCTAssertEqual(page.adjustedContentInset.bottom, amount, "the keyboard's room on the viewport")
            XCTAssertEqual(entry.batchStart, 0, "\(amount): the list's port did not move")
            XCTAssertEqual(list.contentOffset, offset, "\(amount): nor did the list")
        }

        ScrollInsetsIOS.writeImplicitKeyboard(page, in: host.view, amount: 200)
        node.toTopBegan = CACurrentMediaTime()
        page.contentOffset.y = -100
        XCTAssertEqual(page.contentOffset.y, -100)
        ScrollInsetsIOS.writeImplicitKeyboard(page, in: host.view, amount: 200)
        XCTAssertEqual(page.contentOffset.y, 0, "the list's scroll to top cannot hold the page outside its range")
    }

    /// Shrinking a top reservation, releasing `scrollTerms`, hiding a top-reached bar, or shrinking a bottom inset
    /// alongside a -100 row-height shift in the same batch must report the writer's unclamped offset to `portMoved` so
    /// clamping `contentOffset` does not corrupt `entry.batchStart` (LLP 1123 D13, D14).
    func testInsetShrinkWithNegativeRowShiftKeepsScrollTopAndRow() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer { p.reset(); window.isHidden = true }

        func termsOp(reach: Double, top: Double?, bottom: Double? = nil) -> [String: Any] {
            ["op": "scrollTerms", "id": 1, "scrollTerms": [
                "reach": [reach, 0.0, 0.0, 0.0],
                "reserved": [top as Any? ?? NSNull(), NSNull(), bottom as Any? ?? NSNull(), NSNull()],
                "keyboard": [0.0, 0.0, 0.0, 0.0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
            ]]
        }

        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20,
                "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 600.0, "w": 300.0, "h": 50.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 1000.0],
            termsOp(reach: 0, top: 100),
        ]))
        let node = try XCTUnwrap(p.views[1]), row = try XCTUnwrap(p.views[2]), scroll = try XCTUnwrap(node.scroll)
        func scrollTop() -> CGFloat { scroll.contentOffset.y + node.scrollTopInset(scroll) }
        func rowInHost() -> CGFloat { row.convert(row.bounds, to: host.view).minY }

        // 1. Top reservation shrink (`100 -> 0` via `ScrollInsetsIOS.write`) with a -100 row-height shift.
        scroll.contentOffset.y = 480 // scrollTop = 580; row at 600 sits 20 pt below the 100 pt reservation (y = 120)
        XCTAssertEqual(scrollTop(), 580, accuracy: 0.5)
        XCTAssertEqual(rowInHost(), 120, accuracy: 0.5)
        var seq = p.listHost.entries[1]?.cursor.sequence ?? 0
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 2, "scrollSequence": seq, "count": 20,
                "totalExtent": 900, "rows": [["view": 2, "root": 2, "epoch": 1]],
                "correction": ["scrollSequence": seq, "from": 580.0, "offset": 480.0] as [String: Any]]]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 500.0, "w": 300.0, "h": 50.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 900.0],
            termsOp(reach: 0, top: 0),
        ]))
        XCTAssertEqual(scroll.adjustedContentInset.top, 0, accuracy: 0.5)
        XCTAssertEqual(scrollTop(), 480, accuracy: 0.5, "top reservation shrink with -100 shift keeps scrollTop 480")
        XCTAssertEqual(rowInHost(), 20, accuracy: 0.5, "anchored row stays 20 pt below the top after reservation shrinks")

        // 2. `scrollTerms` withdrawal (`ScrollInsetsIOS.release`) with a -100 row-height shift.
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 3, "scrollSequence": p.listHost.entries[1]?.cursor.sequence ?? 0, "count": 20,
                "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 600.0, "w": 300.0, "h": 50.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 1000.0],
            termsOp(reach: 0, top: 100),
        ]))
        scroll.contentOffset.y = 480
        XCTAssertEqual(scrollTop(), 580, accuracy: 0.5)
        seq = p.listHost.entries[1]?.cursor.sequence ?? 0
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 4, "scrollSequence": seq, "count": 20,
                "totalExtent": 900, "rows": [["view": 2, "root": 2, "epoch": 1]],
                "correction": ["scrollSequence": seq, "from": 580.0, "offset": 480.0] as [String: Any]]]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 500.0, "w": 300.0, "h": 50.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 900.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": NSNull()],
        ]))
        XCTAssertEqual(scroll.adjustedContentInset.top, 0, accuracy: 0.5)
        XCTAssertEqual(scrollTop(), 480, accuracy: 0.5, "scrollTerms release with -100 shift keeps scrollTop 480")
        XCTAssertEqual(rowInHost(), 20, accuracy: 0.5, "anchored row stays at y = 20 after scrollTerms release")

        // 3. Top-reached bar hide (`reach: 100 -> 0`, `reserved: 100 -> 0`) with a -100 row-height shift.
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 5, "scrollSequence": p.listHost.entries[1]?.cursor.sequence ?? 0, "count": 20,
                "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 100.0, "w": 300.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 550.0, "w": 300.0, "h": 50.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 1000.0],
            termsOp(reach: 100, top: 100),
        ]))
        scroll.contentOffset.y = 450 // scrollTop = 550, listOffset = 450; row at 550 sits flush below the 100 pt bar
        XCTAssertEqual(scrollTop(), 550, accuracy: 0.5)
        XCTAssertEqual(rowInHost(), 100, accuracy: 0.5)
        seq = p.listHost.entries[1]?.cursor.sequence ?? 0
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 6, "scrollSequence": seq, "count": 20,
                "totalExtent": 900, "rows": [["view": 2, "root": 2, "epoch": 1]],
                "correction": ["scrollSequence": seq, "from": 450.0, "offset": 350.0] as [String: Any]]]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 450.0, "w": 300.0, "h": 50.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 900.0],
            termsOp(reach: 0, top: 0),
        ]))
        XCTAssertEqual(scroll.adjustedContentInset.top, 0, accuracy: 0.5)
        XCTAssertEqual(scrollTop(), 450, accuracy: 0.5, "top-reached bar hide with -100 shift keeps scrollTop 450")
        XCTAssertEqual(rowInHost(), 0, accuracy: 0.5, "anchored row stays flush at top after bar hides")

        // 4. Bottom inset shrink (keyboard dismiss `reserved.bottom: 100 -> 0`) with a -100 row-height shift.
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 7, "scrollSequence": p.listHost.entries[1]?.cursor.sequence ?? 0, "count": 20,
                "totalExtent": 900, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 500.0, "w": 300.0, "h": 50.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 900.0],
            termsOp(reach: 0, top: 0, bottom: 100),
        ]))
        scroll.contentOffset.y = 450
        XCTAssertEqual(scrollTop(), 450, accuracy: 0.5)
        XCTAssertEqual(rowInHost(), 50, accuracy: 0.5)
        seq = p.listHost.entries[1]?.cursor.sequence ?? 0
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 8, "scrollSequence": seq, "count": 20,
                "totalExtent": 800, "rows": [["view": 2, "root": 2, "epoch": 1]],
                "correction": ["scrollSequence": seq, "from": 450.0, "offset": 350.0] as [String: Any]]]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 400.0, "w": 300.0, "h": 50.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 800.0],
            termsOp(reach: 0, top: 0, bottom: 0),
        ]))
        XCTAssertEqual(scroll.adjustedContentInset.bottom, 0, accuracy: 0.5)
        XCTAssertEqual(scrollTop(), 350, accuracy: 0.5, "bottom inset shrink with -100 shift keeps scrollTop 350")
        XCTAssertEqual(rowInHost(), 50, accuracy: 0.5, "anchored row stays at y = 50 after bottom inset shrinks")
    }

    /// Closing a port mark before writing `contentOffset` and holding mid-step collection feedback on
    /// `SafeAreaSteps.after` until stepping ends ensures smooth corrections started in feedback batches inside
    /// `ScrollInsetsIOS.write`, `release`, mid-step `contentInset` clamping, `reachScroll`, `finishTerms`, and
    /// `writeTerms` keep their exact target (LLP 1123 D13, D14).
    func testSmoothCorrectionInReentrantBatchInsidePortWritesKeepsTarget() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer { p.listHost.onFeedback = nil; p.listHost.stopAnimation(1); p.reset(); window.isHidden = true }

        func termsOp(reach: Double, top: Double?, bottom: Double? = nil) -> [String: Any] {
            ["op": "scrollTerms", "id": 1, "scrollTerms": [
                "reach": [reach, 0.0, 0.0, 0.0],
                "reserved": [top as Any? ?? NSNull(), NSNull(), bottom as Any? ?? NSNull(), NSNull()],
                "keyboard": [0.0, 0.0, 0.0, 0.0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
            ]]
        }

        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20,
                "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll", "padding_top": 20]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 60.0, "w": 300.0, "h": 240.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 120.0, "w": 300.0, "h": 50.0],
            contentOp(1, 300, 240, padding: [20, 0, 0, 0]),
            ["op": "content", "id": 1, "w": 300.0, "h": 1020.0],
            termsOp(reach: 60, top: 60),
        ]))
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        var rev: UInt64 = 1
        func fireSmoothOnNextFeedback(offset: Double) -> () -> Int {
            var fired = 0
            p.listHost.entries[1]?.lastFacts = nil
            p.listHost.onFeedback = { _ in
                guard fired == 0 else { return }
                fired += 1
                rev += 1
                let seq = p.listHost.entries[1]?.cursor.sequence ?? 0
                p.apply(wireBatch([
                    ["op": "collections", "items": [["view": 1, "revision": rev, "scrollSequence": seq, "count": 20,
                        "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]],
                        "correction": ["scrollSequence": seq, "offset": offset, "smooth": true] as [String: Any]]]],
                ]))
            }
            return { fired }
        }

        // 1. Smooth correction started inside `ScrollInsetsIOS.write`'s offset write (`reserved.top: 60 -> 80`).
        // With `padding_top = 20`, `reach = 60`, `inset.top = 80`, `drawnThrough = 60`: target = 300 + 20 - 80 + 60 = 300.
        scroll.contentOffset.y = 40
        var count = fireSmoothOnNextFeedback(offset: 300)
        ScrollInsetsIOS.write(scroll, in: host.view,
                              terms: .init(reach: [60, 0, 0, 0], reserved: [80, nil, nil, nil],
                                           bandReaches: [true, true, true, true], container: [true, true, true, true]),
                              rows: .init())
        XCTAssertEqual(count(), 1, "ScrollInsetsIOS.write offset write triggered feedback batch")
        XCTAssertEqual(try XCTUnwrap(p.listHost.animationTargets[1]?.y), 300, accuracy: 0.5,
                       "smooth correction started inside ScrollInsetsIOS.write offset write keeps exact target")
        p.listHost.stopAnimation(1)

        // 2. Smooth correction started inside `ScrollInsetsIOS.release`'s offset write (`inset.top: 80 -> 0`).
        // With `padding_top = 20`, `inset.top = 0`, `drawnThrough = 0`: target = 300 + 20 - 0 + 0 = 320.
        scroll.contentOffset.y = 20
        count = fireSmoothOnNextFeedback(offset: 300)
        ScrollInsetsIOS.release(scroll)
        XCTAssertEqual(count(), 1, "ScrollInsetsIOS.release offset write triggered feedback batch")
        XCTAssertEqual(try XCTUnwrap(p.listHost.animationTargets[1]?.y), 320, accuracy: 0.5,
                       "smooth correction started inside ScrollInsetsIOS.release offset write keeps exact target")
        p.listHost.stopAnimation(1)

        // 3. Mid-step `scroll.contentInset = next.content` bottom shrink (`100 -> 0`) + top grow (`60 -> 80`) at max offset.
        // UIKit clamps `contentOffset.y` (`820 -> 720`) inside `setContentInset:`; holding collection feedback until
        // `SafeAreaSteps.stepping` ends keeps the new smooth target at 300 instead of subtracting the outer +20 top delta.
        p.listHost.onFeedback = nil
        p.apply(wireBatch([termsOp(reach: 60, top: 60, bottom: 100)]))
        scroll.contentOffset.y = 820 // max = 1020 + 100 - 300 = 820
        count = fireSmoothOnNextFeedback(offset: 300)
        ScrollInsetsIOS.write(scroll, in: host.view,
                              terms: .init(reach: [60, 0, 0, 0], reserved: [80, nil, 0, nil],
                                           bandReaches: [true, true, true, true], container: [true, true, true, true]),
                              rows: .init())
        XCTAssertEqual(count(), 1, "bottom-shrink clamp inside setContentInset delivered feedback once settled")
        XCTAssertEqual(try XCTUnwrap(p.listHost.animationTargets[1]?.y), 300, accuracy: 0.5,
                       "smooth correction triggered by mid-step setContentInset clamp keeps exact target")
        p.listHost.stopAnimation(1)

        // 3b. Mid-step `setContentInset:` bottom-shrink clamp triggering a nested batch that grows reach and top
        // reservation keeps `batchStart` current and is not clobbered by the outer write's offset write.
        p.listHost.onFeedback = nil
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": 0.0, "y": 60.0, "w": 300.0, "h": 240.0],
            contentOp(1, 300, 240, padding: [20, 0, 0, 0]),
            termsOp(reach: 60, top: 60, bottom: 100),
        ]))
        scroll.contentOffset.y = 820 // max = 1020 + 100 - 300 = 820, scrollTop = 880
        var nestedFired = 0
        p.listHost.entries[1]?.lastFacts = nil
        p.listHost.onFeedback = { _ in
            guard nestedFired == 0 else { return }
            nestedFired += 1
            p.apply(wireBatch([
                ["op": "frame", "id": 1, "x": 0.0, "y": 80.0, "w": 300.0, "h": 220.0],
                contentOp(1, 300, 220, padding: [20, 0, 0, 0]),
                termsOp(reach: 80, top: 100, bottom: 0),
            ]))
        }
        ScrollInsetsIOS.write(scroll, in: host.view,
                              terms: .init(reach: [60, 0, 0, 0], reserved: [60, nil, 0, nil],
                                           bandReaches: [true, true, true, true], container: [true, true, true, true]),
                              rows: .init())
        XCTAssertEqual(nestedFired, 1, "bottom-shrink clamp delivered nested batch once settled")
        XCTAssertEqual(scroll.adjustedContentInset.top, 100, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.y, 680, accuracy: 0.5,
                       "nested batch after bottom-shrink clamp keeps scrollTop 780 without outer-write clobber")

        // 4. `reachScroll` outside a batch growing `reach.top` into `host.view.safeAreaInsets.top`.
        // Closing `reachScroll`'s mark inside `SafeAreaSteps.stepping` before restoring offset keeps target = 300 + 20 = 320.
        p.listHost.onFeedback = nil
        host.additionalSafeAreaInsets.top = 60
        window.layoutIfNeeded()
        let safeTop = host.view.safeAreaInsets.top
        XCTAssertGreaterThanOrEqual(safeTop, 60)
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": 0.0, "y": Double(safeTop), "w": 300.0, "h": Double(400 - safeTop)],
            contentOp(1, 300, Double(400 - safeTop), padding: [20, 0, 0, 0]),
            ["op": "scrollTerms", "id": 1, "scrollTerms": NSNull()],
        ]))
        scroll.contentInsetAdjustmentBehavior = .automatic
        window.layoutIfNeeded()
        XCTAssertEqual(scroll.adjustedContentInset.top, 0, accuracy: 0.5, "below safeTop before reach grows")
        scroll.contentOffset.y = 100
        count = fireSmoothOnNextFeedback(offset: 300)
        node.setReach(UIEdgeInsets(top: safeTop, left: 0, bottom: 0, right: 0))
        XCTAssertEqual(count(), 1, "reachScroll triggered feedback once settled")
        XCTAssertEqual(scroll.adjustedContentInset.top, safeTop, accuracy: 0.5)
        XCTAssertEqual(try XCTUnwrap(p.listHost.animationTargets[1]?.y), 320, accuracy: 0.5,
                       "smooth correction started from reachScroll keeps exact target")
        p.listHost.stopAnimation(1)

        // 5. `finishTerms` outside a batch (as in `applyPresentOnly` where `batchDepth == 0`) with reach and a non-nil
        // reservation changing together holds feedback until stepping finishes, so `onFeedback` sees the final inset
        // and port size and keeps the smooth correction's target exact.
        p.listHost.onFeedback = nil
        let reservedTop = safeTop + 40
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": 0.0, "y": Double(safeTop), "w": 300.0, "h": Double(400 - safeTop)],
            contentOp(1, 300, Double(400 - safeTop), padding: [20, 0, 0, 0]),
            ["op": "scrollTerms", "id": 1, "scrollTerms": NSNull()],
        ]))
        scroll.contentInsetAdjustmentBehavior = .automatic
        window.layoutIfNeeded()
        XCTAssertEqual(scroll.adjustedContentInset.top, 0, accuracy: 0.5)
        // Scroll near the pre-reach max (`1020 - (400 - safeTop)`) and shrink `content` so `placePreparedScroll -> fitScroll()`
        // clamps `contentOffset` and `finishTerms`'s `restoreScrollOffset` writes `contentOffset` before `writeTermsInsets`.
        scroll.contentOffset.y = 740
        node.content = CGSize(width: 300, height: 900)
        node.more.scrollTerms = ScrollTerms(reach: [safeTop, 0, 0, 0], reserved: [reservedTop, nil, nil, nil],
                                            keyboard: [0, 0, 0, 0], bandReaches: [true, true, true, true],
                                            container: [true, true, true, true])
        var observedInset: CGFloat = -1
        var observedPortMain: Double = -1
        var termsFired = 0
        p.listHost.entries[1]?.lastFacts = nil
        p.listHost.onFeedback = { _ in
            guard termsFired == 0 else { return }
            termsFired += 1
            observedInset = scroll.adjustedContentInset.top
            observedPortMain = p.listHost.geometry(1)?.portMain ?? -1
            rev += 1
            let seq = p.listHost.entries[1]?.cursor.sequence ?? 0
            p.apply(wireBatch([
                ["op": "collections", "items": [["view": 1, "revision": rev, "scrollSequence": seq, "count": 20,
                    "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]],
                    "correction": ["scrollSequence": seq, "offset": 300.0, "smooth": true] as [String: Any]]]],
            ]))
        }
        SafeAreaSteps.stepping {
            if let state = node.prepareTermsReach() {
                let chain = node.collectCoverChain(from: node)
                _ = node.applyCoverChainTopDown(chain)
                node.placePreparedScroll(state)
                node.setNeedsLayout()
                node.layoutIfNeeded()
                _ = node.finishTerms(state)
            }
        }
        XCTAssertEqual(termsFired, 1, "finishTerms triggered feedback once stepping ended")
        XCTAssertEqual(observedInset, reservedTop, accuracy: 0.5, "finishTerms feedback sees the final reserved top inset")
        XCTAssertEqual(observedPortMain, 360, accuracy: 0.5, "finishTerms feedback sees the final port height")
        XCTAssertEqual(try XCTUnwrap(p.listHost.animationTargets[1]?.y), 280, accuracy: 0.5,
                       "smooth correction started from finishTerms keeps exact target under reserved top inset")
        p.listHost.stopAnimation(1)

        // 5b. `writeTerms()` outside a batch with reach and a non-nil reservation changing together runs `setReach`
        // and `writeTermsInsets` inside one stepping so feedback sees the final inset, port, and smooth target.
        p.listHost.onFeedback = nil
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": 0.0, "y": Double(safeTop), "w": 300.0, "h": Double(400 - safeTop)],
            contentOp(1, 300, Double(400 - safeTop), padding: [20, 0, 0, 0]),
            ["op": "content", "id": 1, "w": 300.0, "h": 1020.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": NSNull()],
        ]))
        scroll.contentInsetAdjustmentBehavior = .automatic
        window.layoutIfNeeded()
        XCTAssertEqual(scroll.adjustedContentInset.top, 0, accuracy: 0.5)
        // Scroll near the pre-reach max (`1020 - (400 - safeTop)`) so growing `sv.frame` in `reachScroll`
        // clamps `contentOffset` and `reachScroll`'s `restoreScrollOffset` writes `contentOffset` before `writeTermsInsets`.
        scroll.contentOffset.y = 740
        node.more.scrollTerms = ScrollTerms(reach: [safeTop, 0, 0, 0], reserved: [reservedTop, nil, nil, nil],
                                            keyboard: [0, 0, 0, 0], bandReaches: [true, true, true, true],
                                            container: [true, true, true, true])
        observedInset = -1
        observedPortMain = -1
        termsFired = 0
        p.listHost.entries[1]?.lastFacts = nil
        p.listHost.onFeedback = { _ in
            guard termsFired == 0 else { return }
            termsFired += 1
            observedInset = scroll.adjustedContentInset.top
            observedPortMain = p.listHost.geometry(1)?.portMain ?? -1
            rev += 1
            let seq = p.listHost.entries[1]?.cursor.sequence ?? 0
            p.apply(wireBatch([
                ["op": "collections", "items": [["view": 1, "revision": rev, "scrollSequence": seq, "count": 20,
                    "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]],
                    "correction": ["scrollSequence": seq, "offset": 300.0, "smooth": true] as [String: Any]]]],
            ]))
        }
        _ = node.writeTerms()
        XCTAssertEqual(termsFired, 1, "writeTerms triggered feedback once stepping ended")
        XCTAssertEqual(observedInset, reservedTop, accuracy: 0.5, "writeTerms feedback sees the final reserved top inset")
        XCTAssertEqual(observedPortMain, 360, accuracy: 0.5, "writeTerms feedback sees the final port height")
        XCTAssertEqual(try XCTUnwrap(p.listHost.animationTargets[1]?.y), 280, accuracy: 0.5,
                       "smooth correction started from writeTerms keeps exact target under reserved top inset")
        p.listHost.stopAnimation(1)

        // 6. A pre-existing smooth animation's target is already shifted before `ScrollInsetsIOS.write` writes
        // `contentOffset`, so synchronous `onScrolled` reactions read settled `geometry(1)`.
        p.listHost.onFeedback = nil
        host.additionalSafeAreaInsets.top = 0
        window.layoutIfNeeded()
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": 0.0, "y": 60.0, "w": 300.0, "h": 240.0],
            contentOp(1, 300, 240, padding: [20, 0, 0, 0]),
            termsOp(reach: 60, top: 60),
        ]))
        scroll.contentOffset.y = 40
        p.listHost.correct(1, top: 300, extent: 1000, smooth: true, authored: true)
        XCTAssertEqual(try XCTUnwrap(p.listHost.geometry(1)).offset, 300, accuracy: 0.5)
        var observedDuringWrite: Double?
        p.onScrolled = { id, _, _ in
            guard id == 1, observedDuringWrite == nil else { return }
            observedDuringWrite = p.listHost.geometry(1)?.offset
        }
        defer { p.onScrolled = nil }
        ScrollInsetsIOS.write(scroll, in: host.view,
                              terms: .init(reach: [60, 0, 0, 0], reserved: [80, nil, nil, nil],
                                           bandReaches: [true, true, true, true], container: [true, true, true, true]),
                              rows: .init())
        XCTAssertEqual(try XCTUnwrap(observedDuringWrite), 300, accuracy: 0.5,
                       "synchronous scroll reaction inside ScrollInsetsIOS.write reads settled animation target")
        p.listHost.stopAnimation(1)
    }

    /// Growing bottom reach on a windowed list at offset 0 outside a batch must not drop its non-user
    /// `changed(id, user: false)` layout notice when `contentOffset` does not move (LLP 1123 D13, D14).
    func testBottomReachGrowthOutsideBatchAtOffsetZeroReportsLargerPort() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer { p.listHost.onFeedback = nil; p.reset(); window.isHidden = true }

        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20,
                "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 240.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 50.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 1000.0],
        ]))
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        window.layoutIfNeeded()
        var fired = 0
        p.listHost.onFeedback = { _ in fired += 1 }
        waitForMainQueue()
        p.listHost.flushIfNeeded()
        XCTAssertEqual(p.listHost.entries[1]?.lastFacts?.portMain ?? 0, 240, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.y, 0, accuracy: 0.5)

        fired = 0
        node.setReach(UIEdgeInsets(top: 0, left: 0, bottom: 80, right: 0))
        waitForMainQueue()
        XCTAssertGreaterThanOrEqual(fired, 1, "non-user layout notice from bottom reach growth scheduled feedback")
        XCTAssertEqual(p.listHost.entries[1]?.lastFacts?.portMain ?? 0, 320, accuracy: 0.5,
                       "reported portMain reflects the 80 pt larger bottom reach")
    }

    /// Collection feedback triggered during `ScrollInsetsIOS.write` or `ContributionsIOS.apply()` prefix stepping
    /// runs only after stepping ends with `writing == 0`, settled `kept(under:)`, `own.written`, and final safe-area
    /// insets, and never fires on a document replaced by `reset()` (LLP 1123 D11, D14).
    func testSafeAreaStepsHoldsCollectionFeedbackUntilSettledAcrossWriteContributionsAndReset() throws {
        final class LayoutOnSafeAreaController: UIViewController {
            var propagateOnSafeArea = false
            override func viewSafeAreaInsetsDidChange() {
                super.viewSafeAreaInsetsDidChange()
                if propagateOnSafeArea { view.layoutIfNeeded() }
            }
        }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        let host = LayoutOnSafeAreaController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer {
            p.listHost.onFeedback = nil
            ContributionsIOS.existing(on: host)?.writeRoot(10, additional: .zero, padding: .zero)
            ContributionsIOS.existing(on: host)?.writeRoot(11, additional: .zero, padding: .zero)
            p.reset()
            window.isHidden = true
        }

        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20,
                "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "props": ["scrollStart": "end"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 50.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 1000.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": [
                "reach": [0.0, 0.0, 0.0, 0.0],
                "reserved": [60.0, NSNull(), NSNull(), NSNull()],
                "keyboard": [0.0, 0.0, 0.0, 0.0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
            ]],
        ]))
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        scroll.contentOffset.y = 40
        scroll.judgeEnd(settledNow: true)
        XCTAssertFalse(scroll.restsAtEnd)

        // 1. Feedback from `ScrollInsetsIOS.write` sees `writing == 0`, settled `kept(under:)`, and updated `written`.
        var observedWriting = -1
        var observedWrittenTop: CGFloat = -1
        var observedRestsAtEnd = false
        var observedStepping = true
        var writeFired = 0
        p.listHost.entries[1]?.lastFacts = nil
        p.listHost.onFeedback = { _ in
            guard writeFired == 0 else { return }
            writeFired += 1
            observedWriting = ScrollInsetsIOS.writing
            observedStepping = SafeAreaSteps.isStepping
            observedWrittenTop = scroll.written?.content.top ?? -1
            let saved = scroll.contentOffset
            scroll.contentOffset.y = scroll.end(under: scroll.adjustedContentInset)
            scroll.judgeEnd()
            observedRestsAtEnd = scroll.restsAtEnd
            scroll.contentOffset = saved
            scroll.judgeEnd()
        }
        ScrollInsetsIOS.write(scroll, in: host.view,
                              terms: .init(reach: [0, 0, 0, 0], reserved: [80, nil, nil, nil],
                                           bandReaches: [true, true, true, true], container: [true, true, true, true]),
                              rows: .init())
        XCTAssertEqual(writeFired, 1, "ScrollInsetsIOS.write delivered collection feedback once stepping ended")
        XCTAssertEqual(observedWriting, 0, "ScrollInsetsIOS.writing is zero before collection feedback runs")
        XCTAssertFalse(observedStepping, "collection feedback runs at SafeAreaSteps depth 0")
        XCTAssertEqual(observedWrittenTop, 80, accuracy: 0.5, "own.written holds the new inset before feedback runs")
        XCTAssertTrue(observedRestsAtEnd, "kept(under:) has already settled ScrollView before feedback runs")

        // 2. `ContributionsIOS.apply()` prefix stepping holds collection feedback until the settled insets land.
        p.listHost.onFeedback = nil
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": NSNull()]]))
        scroll.contentInsetAdjustmentBehavior = .automatic
        let ledger = ContributionsIOS.of(host)
        ledger.writeRoot(10, additional: UIEdgeInsets(top: 0, left: 0, bottom: 100, right: 0), padding: .zero)
        window.layoutIfNeeded()
        XCTAssertGreaterThanOrEqual(scroll.adjustedContentInset.bottom, 100)
        // Scroll to the maximum under bottom = 100 so prefix step 0 (`additionalSafeAreaInsets = .zero`) clamps synchronously.
        scroll.contentOffset.y = scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height
        var contribFired = 0
        var observedAdditional = UIEdgeInsets.zero
        p.listHost.entries[1]?.lastFacts = nil
        p.listHost.onFeedback = { _ in
            guard contribFired == 0 else { return }
            contribFired += 1
            observedAdditional = host.additionalSafeAreaInsets
        }
        host.propagateOnSafeArea = true
        ledger.writeRoot(11, additional: UIEdgeInsets(top: 40, left: 0, bottom: 0, right: 0), padding: .zero)
        host.propagateOnSafeArea = false
        XCTAssertEqual(contribFired, 1, "ContributionsIOS prefix clamp delivered feedback once stepping ended")
        XCTAssertEqual(observedAdditional.top, 40, accuracy: 0.5, "feedback sees settled top contribution rather than prefix zero")
        XCTAssertEqual(observedAdditional.bottom, 100, accuracy: 0.5, "feedback sees settled bottom contribution rather than prefix zero")

        // 3. A held callback does not fire on a document replaced by `reset()` before stepping ends.
        var postResetFired = 0
        p.listHost.entries[1]?.lastFacts = nil
        p.listHost.onFeedback = { _ in postResetFired += 1 }
        SafeAreaSteps.stepping {
            p.listHost.changed(1, user: true, sequenceAdvanced: true)
            p.reset()
            p.apply(wireBatch([
                ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20,
                    "totalExtent": 1000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
                ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
                ["op": "create", "id": 2, "kind": "view"],
                ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 240.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 50.0],
                ["op": "content", "id": 1, "w": 300.0, "h": 1000.0],
            ]))
        }
        XCTAssertNotNil(p.listHost.entries[1], "replacement list with the same id is mounted before stepping ends")
        XCTAssertEqual(postResetFired, 0, "reset() invalidates held SafeAreaSteps.after collection callbacks")
    }

    /// A live-drag `scrollViewDidScroll` inside `SafeAreaSteps.stepping` (including reversed-axis `applyContentSize`)
    /// holds its scroll event until stepping ends and delivers it once with settled metrics, skips stale incarnations,
    /// and delivers synchronously for a live drag outside stepping (LLP 1123 D11, D14).
    func testScrollEventDuringSafeAreaStepsDeliversOnceSettledAndSynchronouslyDuringLiveDrag() throws {
        final class TrackingScroll: ScrollView {
            var liveTracking = false
            override var isTracking: Bool { liveTracking }
        }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer {
            p.onScroll = nil
            p.reset()
            window.isHidden = true
            #if EXACT_INSPECT
            ScrollInsetsIOS.foreignWrites = []
            #endif
        }

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll"], "handlers": ["scroll"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 1000.0],
        ]))
        let node = try XCTUnwrap(p.views[1])
        let sv = TrackingScroll(frame: node.laidOutBox)
        sv.contentInsetAdjustmentBehavior = .never
        sv.contentSize = CGSize(width: 300, height: 1000)
        sv.delegate = node
        node.scroll?.removeFromSuperview()
        node.addSubview(sv)
        node.scroll = sv
        sv.writtenWhole = true

        var events: [[Double]] = []
        p.onScroll = { id, metrics in
            guard id == 1 else { return }
            events.append(metrics)
        }
        sv.liveTracking = true

        // 1. Inside `SafeAreaSteps.stepping`, scroll event is held mid-step and delivered once at stepping's end
        // (without draining a later main-queue turn) with the final settled metrics.
        SafeAreaSteps.stepping {
            sv.contentInset.top = 40
            sv.contentOffset.y = 0
            node.scrollViewDidScroll(sv)
            XCTAssertTrue(events.isEmpty, "scroll event does not fire synchronously mid-step inside SafeAreaSteps.stepping")
            sv.contentInset.top = 80
            sv.contentOffset.y = 20 // settled scrollTop = 100
        }
        XCTAssertEqual(events.count, 1, "held scroll event delivers immediately once stepping ends")
        XCTAssertEqual(events.first?[1] ?? -1, 100, accuracy: 0.5, "delivered scroll event reads settled scrollTop 100")

        // 2. Outside `SafeAreaSteps.stepping`, live drag delivers `onScroll` synchronously.
        sv.contentOffset.y = 50 // scrollTop = 130
        node.scrollViewDidScroll(sv)
        XCTAssertEqual(events.count, 2, "live drag outside stepping delivers scroll event synchronously")
        XCTAssertEqual(events.last?[1] ?? -1, 130, accuracy: 0.5)

        // 3. Reversed-axis `applyContentSize` (`contentSize` + `contentShift` + `contentOffset`) runs inside stepping
        // so an intermediate `contentSize` clamp does not emit a mid-step scroll event before `contentShift` lands.
        sv.contentInset = .zero
        sv.contentOffset.y = 600
        node.content = CGSize(width: 300, height: 1000)
        node.contentOrigin = CGPoint(x: 0, y: -200)
        node.fitScroll()
        events.removeAll()
        // Shrink content and shift origin while scrolled near max so `sv.contentSize = size` clamps before `contentShift` updates.
        sv.contentOffset.y = sv.contentSize.height - sv.bounds.height
        node.content = CGSize(width: 300, height: 700)
        node.contentOrigin = CGPoint(x: 0, y: -50)
        node.fitScroll()
        let expectedTop = Double(sv.contentOffset.y + node.scrollTopInset(sv))
        XCTAssertEqual(events.count, 1, "applyContentSize emits one settled scroll event rather than a mid-step clamp event")
        XCTAssertEqual(events.first?[1] ?? -1, expectedTop, accuracy: 0.5, "applyContentSize emits settled reversed-axis scrollTop")

        // 4. Recycling (`incarnation = 0`) before stepping ends suppresses the held scroll event.
        let beforeRecycle = events.count
        SafeAreaSteps.stepping {
            sv.contentOffset.y = 10
            node.scrollViewDidScroll(sv)
            node.incarnation = 0
        }
        XCTAssertEqual(events.count, beforeRecycle, "recycled incarnation suppresses held SafeAreaSteps.after scroll event")
    }

    /// `node`'s reach into a band `reach` deep, with the inset D14's writer gives it for that band (LLP 1123 D13, D14):
    /// the scroll view's frame grows into the band. Outside a batch its CSS `scrollTop` is kept, as the writer keeps it;
    /// inside one (`inBatch`) the list's batch keeps its place as it ends (`keepStart`).
    private func reachBand(_ node: NodeView, _ reach: UIEdgeInsets, inBatch: Bool = false) {
        guard let sv = node.scrollView else { return XCTFail("the list has a scroll view") }
        let old = node.reach
        node.setReach(reach)
        sv.contentInset.top += reach.top - old.top
        sv.contentInset.bottom += reach.bottom - old.bottom
        if !inBatch { sv.contentOffset.y -= reach.top - old.top }
    }

    /// A list in a 300 by 200 box, `axis` "x" for a row list, given `reach` and the insets and offset D14's writer
    /// gives it for that reach, its content back where layout put it.
    private func reachedList(in p: Presenter, axis: String, reach: UIEdgeInsets) throws -> (NodeView, UIScrollView) {
        let row = axis == "x" ? (w: 100.0, h: 200.0) : (w: 300.0, h: 50.0)
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "axis": axis, "revision": 1, "scrollSequence": 0, "count": 20,
                "totalExtent": 2000, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": axis == "x" ? ["overflow_x": "scroll"] : ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 50, "y": 50, "w": 300, "h": 200],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": row.w, "h": row.h],
            ["op": "content", "id": 1, "w": row.w, "h": row.h]
        ]))
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        XCTAssertEqual(p.listHost.entries[1]?.snapshot.horizontal, axis == "x")
        node.setReach(reach)
        XCTAssertEqual(scroll.frame.width, 300 + reach.left + reach.right)
        scroll.contentInset = reach
        scroll.contentOffset = CGPoint(x: -reach.left, y: -reach.top)
        return (node, scroll)
    }
}
#endif
