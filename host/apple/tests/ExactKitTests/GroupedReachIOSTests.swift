#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactGroupedLists

/// A grouped list under D13's reach (LLP 1123): its collection's frame grows over the side band once, by the
/// kernel's reach, the list having none of its own since activation, its cards stand inset by UIKit from the depth
/// its layout consumes, and D14's writer writes none of it.
final class GroupedReachIOSTests: GroupedListFixture {
    func testAGroupedListUnderTheKernelsSideReachGrowsOnceAndConsumesTheBand() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a grouped list's side band is a scene window's safe area") }
        let p = presenter { self.model() }
        let root = inScene(p, scene)
        let band = root.view.safeAreaInsets
        try XCTSkipIf(band.left + band.right < 1, "no side band on this device")
        let node = try XCTUnwrap(p.views[1]), l = try list(p), collection = l.collection
        // The list's box between the side bands' inner sides
        let box = CGRect(x: band.left, y: band.top, width: root.view.bounds.width - band.left - band.right, height: root.view.bounds.height - band.top - band.bottom)
        let place = { (height: CGFloat) in p.apply(wireBatch([["op": "frame", "id": 1, "x": box.minX, "y": box.minY, "w": box.width, "h": height]])) }
        place(box.height)
        root.view.layoutIfNeeded()
        let cell = { () throws -> CGRect in
            collection.layoutIfNeeded()
            return collection.convert(try XCTUnwrap(collection.layoutAttributesForItem(at: IndexPath(item: 0, section: 0))).frame, to: root.view)
        }
        // Before the kernel answers, the collection lies at its box: the list has no side reach of its own
        let reached = box.inset(by: UIEdgeInsets(top: 0, left: -band.left, bottom: 0, right: -band.right))
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view), box, "no reach of its own")
        // The kernel's side reach lays it over the bands and D14's writer passes the resolved allowance through layout
        // margins; its reach over a 12-point bar Exact reserves above it, with the sides, grows it by both, and the
        // writer, taking the bar as `reserved`, keeps the cards in place
        let write = { (terms: ScrollTerms) in
            node.more.scrollTerms = terms
            node.writeTerms()
        }
        write(.init(reach: [0, band.right, 0, band.left]))
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view), reached)
        let card = try cell()
        write(.init(reach: [12, band.right, 0, band.left], reserved: [12, nil, nil, nil]))
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view), reached.inset(by: UIEdgeInsets(top: -12, left: 0, bottom: 0, right: 0)), "the bar and the sides")
        XCTAssertEqual(try cell(), card, "the cards where they were under the bar")
        write(.init(reach: [0, band.right, 0, band.left]))
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view), reached, "the bar gone, the sides stay")
        // Through a batch's mount too
        place(box.height + 1)
        place(box.height)
        root.view.layoutIfNeeded()
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view), reached, "the side reach counted once")
        XCTAssertEqual(try cell(), card, "the cards where the list's own reach put them")
        // The writer leaves the side band to the list's layout
        XCTAssertEqual([collection.contentInset.left, collection.contentInset.right], [0, 0])
        XCTAssertEqual([collection.adjustedContentInset.left, collection.adjustedContentInset.right], [0, 0])
        XCTAssertEqual(try cell(), card, "the cards inset from the band once")
        // Under ancestor covering, the collection receives UIKit's real side safe area; per LLP 1123 D14, UIKit's
        // compositional list layout still clears at least its own `safeAreaInsets` without negative content insets
        // when a reservation is shallower or the container edge is ignored
        if band.right > 20 {
            XCTAssertEqual(collection.safeAreaInsets.right, band.right, accuracy: 0.5, "ancestor cover propagates UIKit's side band")
            write(.init(reach: [0, band.right, 0, band.left], reserved: [nil, 20, nil, nil]))
            XCTAssertEqual(try cell().maxX, card.maxX, accuracy: 0.5, "UIKit's real safe area floor holds the card")
            XCTAssertEqual(collection.adjustedContentInset.right, 0, accuracy: 0.5)
            write(.init(reach: [0, band.right, 0, band.left], container: [true, false, true, true]))
            XCTAssertEqual(try cell().maxX, card.maxX, accuracy: 0.5, "ignored container keeps UIKit's safe area floor with no negative inset")
            XCTAssertEqual(collection.adjustedContentInset.right, 0, accuracy: 0.5)
            write(.init(reach: [0, band.right, 0, band.left]))
            XCTAssertEqual(try cell(), card, "restored to full band")
        }
        // A left reach of 30 more than the band, a reservation clear of the band, given between batches: the
        // frame, the cards and the margins the kernel is told follow at once
        let margins = try XCTUnwrap(l.margins())
        write(.init(reach: [0, band.right, 0, band.left + 30], reserved: [nil, nil, nil, band.left + 30]))
        let wider = reached.inset(by: UIEdgeInsets(top: 0, left: -30, bottom: 0, right: 0))
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view), wider, "the frame, with no batch")
        XCTAssertEqual(try cell(), card, "the cards where they were")
        XCTAssertEqual(try XCTUnwrap(l.margins()), margins, "the margins mapped by the new reach")
        // The writer, the reservation as `reserved`, under `never` and `always`: no side inset of its own, UIKit's
        // adjustment over the consumed depth cancelled, and the cards where they were
        for adjustment in [UIScrollView.ContentInsetAdjustmentBehavior.never, .always] {
            var rows = ScrollInsetsIOS.Rows()
            rows.adjustment = adjustment
            ScrollInsetsIOS.write(collection, in: root.view, terms: .init(reach: [0, band.right, 0, band.left + 30], reserved: [nil, nil, nil, band.left + 30]), rows: rows)
            XCTAssertEqual([collection.adjustedContentInset.left, collection.adjustedContentInset.right], [0, 0], "\(adjustment.rawValue)")
            XCTAssertEqual(try cell(), card, "\(adjustment.rawValue): the cards inset once")
        }
    }

    /// A grouped list over a side band keeps its layout while the top of its safe area moves, as a large title moves it
    /// on each frame of its collapse. Where the side insets `safeAreaInsets` returns differ from those UIKit keeps for
    /// the collection, UIKit resolves the list's layout again at every change of the safe area, its section provider
    /// included (iPhone Duo simulator, iOS 27.1), so the collection returns UIKit's own and clears the band with its
    /// layout margins (LLP 1123 D15).
    func testAGroupedListOverASideBandKeepsItsLayoutWhileItsTopSafeAreaMoves() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a grouped list's side band is a scene window's safe area") }
        let p = presenter { self.model() }
        let root = inScene(p, scene)
        let band = root.view.safeAreaInsets
        try XCTSkipIf(band.left + band.right < 1, "no side band on this device")
        let node = try XCTUnwrap(p.views[1]), collection = try list(p).collection
        let layout = try XCTUnwrap(collection.collectionViewLayout as? GroupedLayout)
        p.apply(wireBatch([["op": "frame", "id": 1, "x": band.left, "y": band.top, "w": root.view.bounds.width - band.left - band.right,
                            "h": root.view.bounds.height - band.top - band.bottom]]))
        node.more.scrollTerms = .init(reach: [0, band.right, 0, band.left])
        node.writeTerms()
        root.view.layoutIfNeeded()
        let settled = layout.testInvalidations
        for top in [CGFloat(8), 16, 24] {
            root.additionalSafeAreaInsets.top = top
            root.view.layoutIfNeeded()
            XCTAssertEqual(collection.safeAreaInsets.top, top, accuracy: 0.5, "the band moved over the list")
        }
        XCTAssertEqual(layout.testInvalidations, settled, "the layout stands through each move")
    }

    /// The kernel's terms in the batch at whose end the list's collection mounts reach the collection in that batch,
    /// reach and then D14's writer (LLP 1123 D13, D14), rather than when the terms next change.
    func testTermsThatComeBeforeTheCollectionMountsReachItInTheirBatch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "D14's writer writes in a scene window's controller") }
        var shown = false
        let p = presenter { shown ? self.model() : nil }
        let root = inScene(p, scene)
        let node = try XCTUnwrap(p.views[1])
        XCTAssertNil(host(p).lists[1], "no native list yet")
        shown = true
        let terms: [String: Any] = ["reach": [0, 20, 0, 20], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()], "keyboard": [0, 0, 0, 0],
                                    "bandReaches": [true, true, true, true], "container": [true, true, true, true]]
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": terms],
                           ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": Double(node.bounds.width), "h": Double(node.bounds.height + 1)]]))
        let collection = try list(p).collection
        XCTAssertTrue(node.reachGiven, "the kernel's reach is the collection's")
        let box = node.convert(node.laidOutBox, to: root.view)
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view), box.inset(by: UIEdgeInsets(top: 0, left: -20, bottom: 0, right: -20)),
                       "reached in the batch that mounted it")
    }

    /// A batch that moves a list's box and its reach together places the collection once, with the reach laid out for
    /// that box (LLP 1123, the insets model's "Frames"). Placed by the new box and the old reach, it would stand 40
    /// points taller than either layout gives it.
    func testABoxAndAReachThatMoveInOneBatchPlaceTheCollectionOnce() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "D14's writer writes in a scene window's controller") }
        let p = presenter(height: 200) { self.model() }
        let root = inScene(p, scene)
        let terms = { (top: Double) -> [String: Any] in
            ["reach": [top, 0, 0, 0], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()], "keyboard": [0, 0, 0, 0],
             "bandReaches": [true, true, true, true], "container": [true, true, true, true]]
        }
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": terms(40)], ["op": "frame", "id": 1, "x": 0.0, "y": 100.0, "w": 402.0, "h": 200.0]]))
        let collection = try list(p).collection
        collection.layoutIfNeeded()
        let end = { collection.contentSize.height + collection.adjustedContentInset.bottom - collection.bounds.height }
        collection.contentOffset.y = end()
        let frame = { () -> [CGFloat] in
            let f = collection.convert(collection.bounds, to: root.view)
            return [f.minX, f.minY, f.width, f.height].map { ($0 * 2).rounded() / 2 }
        }
        XCTAssertEqual(frame(), [0, 60, 402, 240], "the box and the 40 points above it")
        // The box takes the 40 points as the reach above it goes: the collection is never as tall as the new box and the
        // old reach
        var heights: Set<CGFloat> = []
        let watch = collection.layer.observe(\.bounds, options: [.new]) { layer, _ in heights.insert((layer.bounds.height * 2).rounded() / 2) }
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": terms(0)], ["op": "frame", "id": 1, "x": 0.0, "y": 60.0, "w": 402.0, "h": 240.0]]))
        watch.invalidate()
        XCTAssertEqual(heights.subtracting([240]), [], "placed only at the height both layouts give it")
        collection.layoutIfNeeded()
        XCTAssertEqual(frame(), [0, 60, 402, 240], "where it stood")
        XCTAssertEqual(collection.contentOffset.y, end(), accuracy: 0.5, "at its end")
    }

    func testACustomHeaderAndTheMarginsFollowTheKernelsReachAndItsZero() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a grouped list's side band is a scene window's safe area") }
        let p = presenter { self.favorites("inset-grouped") }
        p.apply(wireBatch(headerOps()))
        let root = inScene(p, scene)
        let band = root.view.safeAreaInsets
        try XCTSkipIf(band.right < 1, "no right band on this device")
        let node = try XCTUnwrap(p.views[1]), l = try list(p), collection = l.collection, avatar = try XCTUnwrap(p.views[41])
        // The list's box over the right band, laid out across the whole width
        let box = CGRect(x: 0, y: band.top, width: root.view.bounds.width, height: root.view.bounds.height - band.top - band.bottom)
        p.apply(wireBatch([["op": "frame", "id": 1, "x": box.minX, "y": box.minY, "w": box.width, "h": box.height]]))
        root.view.layoutIfNeeded()
        let header = { () -> CGFloat in collection.layoutIfNeeded(); return avatar.convert(avatar.bounds, to: node).minX - node.laidOutBox.minX }
        let card = { () throws -> CGRect in
            collection.layoutIfNeeded()
            return collection.convert(try XCTUnwrap(collection.layoutAttributesForItem(at: IndexPath(item: 0, section: 0))).frame, to: root.view)
        }
        let (kernels, cards) = (header(), try card())
        // A left reach of 30 with matching reservation, between batches, then a top reach too: the header and the cards
        // stay where the kernel and UIKit put them, and the sampled margins follow at once
        let margins = try XCTUnwrap(l.margins())
        let write = { (terms: ScrollTerms?) in
            node.more.scrollTerms = terms
            node.writeTerms()
        }
        write(.init(reach: [0, 0, 0, 30], reserved: [nil, nil, nil, 30]))
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view).minX, -30)
        XCTAssertEqual(header(), kernels, accuracy: 0.5, "the header where the kernel put it")
        XCTAssertEqual(try XCTUnwrap(l.margins()), margins, "the margins mapped by the new reach")
        // A vertical scroll reports no `scrollLeft` for the reach the list's layout consumes
        var reported: Double?
        p.onScrolled = { _, x, _ in reported = x }
        collection.contentOffset.y += 40
        XCTAssertEqual(try XCTUnwrap(reported), 0, accuracy: 0.5, "scrollLeft at rest")
        XCTAssertEqual(header(), kernels, accuracy: 0.5)
        collection.contentOffset.y -= 40
        write(.init(reach: [20, 0, 0, 30], reserved: [20, nil, nil, 30]))
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view).minX, -30, "the kernel's one reach holds a top band and the side")
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view).maxX, box.maxX)
        XCTAssertEqual(header(), kernels, accuracy: 0.5)
        XCTAssertEqual([try card().minX, try card().maxX], [cards.minX, cards.maxX])
        write(.init())
        // The kernel's answer of zero: the collection lies at the box, over the band, whose depth UIKit gives it and the
        // list consumes; the writer under `never` leaves it to the layout, its region observed or ignored, since an inset
        // does not move the cards UIKit lays out from the safe area
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view), box)
        XCTAssertEqual((collection as? BandConsumer)?.consumedBand[1] ?? 0, band.right, accuracy: 0.5, "the inherited side depth the layout clears")
        var never = ScrollInsetsIOS.Rows()
        never.adjustment = .never
        ScrollInsetsIOS.write(collection, in: root.view, terms: .init(), rows: never)
        XCTAssertEqual(collection.contentInset.right, 0, "the band cleared once, by the layout")
        XCTAssertEqual(header(), kernels, accuracy: 0.5)
        let observed = try card()
        ScrollInsetsIOS.write(collection, in: root.view, terms: .init(container: [true, false, true, true]), rows: never)
        XCTAssertEqual(collection.contentInset.right, 0, "ignored")
        collection.contentInset.right = -band.right
        XCTAssertEqual(try card().maxX, observed.maxX, accuracy: 0.5, "a negative inset leaves the card")
        collection.contentInset.right = 0
    }

    func testAGroupedListsFirstKernelAnswerOfZeroLaysItAtItsBox() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a grouped list's side band is a scene window's safe area") }
        let p = presenter { self.model() }
        let root = inScene(p, scene)
        let band = root.view.safeAreaInsets
        try XCTSkipIf(band.left + band.right < 1, "no side band on this device")
        let node = try XCTUnwrap(p.views[1]), collection = try list(p).collection
        let box = CGRect(x: band.left, y: band.top, width: root.view.bounds.width - band.left - band.right, height: root.view.bounds.height - band.top - band.bottom)
        let place = { (height: CGFloat) in p.apply(wireBatch([["op": "frame", "id": 1, "x": box.minX, "y": box.minY, "w": box.width, "h": height]])) }
        place(box.height)
        root.view.layoutIfNeeded()
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view), box, "no reach of its own before the kernel answers")
        node.setReach(UIEdgeInsets(top: 0, left: band.left, bottom: 0, right: band.right))
        XCTAssertNotEqual(collection.convert(collection.bounds, to: root.view), box, "the kernel's side reach")
        node.setReach(.zero)
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view), box, "the kernel's zero, at once")
        place(box.height + 1)
        place(box.height)
        XCTAssertEqual(collection.convert(collection.bounds, to: root.view), box, "and through a batch's mount")
    }

    /// A plain or grouped list beside a side band (the folded iPhone Duo's strip), which the kernel's reach lays it
    /// over (LLP 1123 D13, D15): its cells span the collection across the band natively so their backgrounds run to
    /// the screen's edge, while layout margins keep their content, accessories, and inter-row separators inside the
    /// safe area, matching a hand-built UIKit list; zero reach brings the cells back to the box.
    func testAPlainListsGroundReachesAcrossTheBandOnceAndFollowsTheKernelsReach() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a grouped list's side band is a scene window's safe area") }
        for style in ["plain", "grouped"] {
            let p = presenter(props: ["listStyle": style]) { self.model(style) }
            let root = inScene(p, scene)
            let band = root.view.safeAreaInsets
            try XCTSkipIf(band.right < 1, "no right band on this device")
            let box = CGRect(x: band.left, y: band.top, width: root.view.bounds.width - band.left - band.right, height: root.view.bounds.height - band.top - band.bottom)
            p.apply(wireBatch([["op": "frame", "id": 1, "x": box.minX, "y": box.minY, "w": box.width, "h": box.height]]))
            let node = try XCTUnwrap(p.views[1])
            let collection = try list(p).collection
            let write = { (terms: ScrollTerms) in
                node.more.scrollTerms = terms
                node.writeTerms()
                root.view.layoutIfNeeded()
                collection.layoutIfNeeded()
            }
            write(.init(reach: [0, band.right, 0, 0]))
            let cell = try XCTUnwrap(try self.cell(p, 10) as? GroupedCell)
            XCTAssertEqual(cell.convert(cell.bounds, to: root.view).maxX, root.view.bounds.maxX, accuracy: 0.5, "\(style): the cell spans the band natively")
            XCTAssertLessThanOrEqual(cell.convert(cell.contentView.frame, to: root.view).maxX, box.maxX + 0.5, "\(style): row content stays inside the safe area")
            let trailing = cell.effectiveUserInterfaceLayoutDirection == .rightToLeft ? cell.layoutMargins.left : cell.layoutMargins.right
            XCTAssertGreaterThanOrEqual(trailing, band.right - 0.5, "\(style): cell layout margins clear the band")
            // Separators stay UIKit's default (stopping at the safe area's inner edge, not extended across the band)
            let line = try list(p).separator(UIListSeparatorConfiguration(listAppearance: style == "plain" ? .plain : .grouped), at: IndexPath(item: 1, section: 0))
            XCTAssertEqual(line.bottomSeparatorInsets.trailing, UIListSeparatorConfiguration.automaticInsets.trailing, "\(style): separator stays UIKit's")
            write(.init())
            XCTAssertEqual(cell.convert(cell.bounds, to: root.view).maxX, box.maxX, accuracy: 0.5, "\(style): with no reach, the cell ends at the box")
            write(.init(reach: [0, band.right, 0, 0]))
            XCTAssertEqual(cell.convert(cell.bounds, to: root.view).maxX, root.view.bounds.maxX, accuracy: 0.5, "\(style): the kernel's reach again spans the band")
            window.isHidden = true
        }
    }

    /// A grouped list's padding is room around its sections, which D14's writer holds as a held term once it holds the
    /// collection: a change of the padding writes the collection again through the writer, the list's own inset
    /// writes leaving it (LLP 1123 D14).
    func testTheWriterHoldsAGroupedListsPaddingAsItsHeldTerm() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        let p = presenter { self.model() }
        _ = inScene(p, scene)
        let node = try XCTUnwrap(p.views[1]), l = try list(p), collection = l.collection
        let pad = { (top: CGFloat) in
            node.applyKernelContentBox(node.bounds, padding: [top, 0, 0, 0])
            l.mount()
        }
        pad(24)
        ScrollInsetsIOS.foreignWrites = []
        node.more.scrollTerms = ScrollTerms()
        node.writeTerms()
        XCTAssertTrue(collection.writerHolds)
        let room = { collection.adjustedContentInset.top - collection.safeAreaInsets.top }
        XCTAssertEqual(room(), 24, accuracy: 0.5, "UIKit's adjustment holds the band, the writer the padding")
        pad(40)
        XCTAssertEqual(room(), 40, accuracy: 0.5, "the new padding, through the writer")
        XCTAssertEqual(ScrollInsetsIOS.foreignWrites, [], "the list leaves the collection the writer holds")
        // UIKit moving the band writes it again with the room it holds now
        collection.rewrite?()
        XCTAssertEqual(room(), 40, accuracy: 0.5)
        ScrollInsetsIOS.foreignWrites = []
    }

    /// `p`'s viewport in a window of `scene`, under a root view controller whose view is the owner's view here.
    private func inScene(_ p: Presenter, _ scene: UIWindowScene) -> UIViewController {
        window.isHidden = true
        window = UIWindow(windowScene: scene)
        window.frame = scene.coordinateSpace.bounds
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        p.viewport.frame = root.view.bounds
        root.view.addSubview(p.viewport)
        root.view.layoutIfNeeded()
        return root
    }
}
#endif
