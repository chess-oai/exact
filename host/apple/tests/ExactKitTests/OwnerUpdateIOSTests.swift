#if os(iOS)
@testable import ExactKit
@testable import ExactNavigation
import UIKit
import XCTest

/// The iOS host's owner update and registered targets (LLP 1123 D2, D9): what it samples from
/// UIKit for a route, `ExactNativeTarget`'s names, and the kernel taking both through
/// `exact_host_covers` kinds 21 and 22.
@MainActor
final class OwnerUpdateIOSTests: XCTestCase {
    private var window: UIWindow?
    private var sessions: [ExactSession] = []
    private var sessionView: UIView?

    override func tearDown() {
        for session in sessions { session.destroy() }
        sessions = []
        sessionView = nil
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    func testARoutesUpdateIsWhatUIKitGivesIt() throws {
        let session = try fixture()
        let (route, view) = try firstRoute(session)
        let update = OwnerUpdateIOS.sample(controller: route, view: view, session: sessionView)
        let sessionTarget = update.relations.first { $0.relation == OwnerUpdateIOS.Relation.session }
        XCTAssertEqual(sessionTarget?.target.id, TargetIds.id(of: try XCTUnwrap(sessionView)))
        XCTAssertEqual(update.band, view.safeAreaInsets)
        // Entry 1 is the route's own view, and the navigation controller holding it is named
        let first = try XCTUnwrap(update.chain.first)
        XCTAssertEqual(first.target.insets, view.safeAreaInsets)
        XCTAssertEqual(first.target.id, TargetIds.id(of: view))
        // Each target's frame is its bounds in its window, the window's its own
        XCTAssertEqual(first.target.frame, view.convert(view.bounds, to: nil))
        // And the window map takes a point of the owner's block, from its origin, where UIKit puts it
        let map = try XCTUnwrap(update.windowMap)
        let point = CGPoint(x: 30, y: 50), origin = view.bounds.origin
        let mapped = point.applying(map), converted = view.convert(CGPoint(x: origin.x + 30, y: origin.y + 50), to: nil)
        XCTAssertEqual(mapped.x, converted.x, accuracy: 0.01)
        XCTAssertEqual(mapped.y, converted.y, accuracy: 0.01)
        let navigation = try XCTUnwrap(route.navigationController?.view)
        let named = update.chain.first { $0.kinds & OwnerUpdateIOS.Kind.navigation != 0 }
        XCTAssertEqual(named?.target.insets, navigation.safeAreaInsets)
        let window = try XCTUnwrap(view.window)
        let windowTarget = update.relations.first { $0.relation == OwnerUpdateIOS.Relation.window }
        XCTAssertEqual(windowTarget?.target.insets, window.safeAreaInsets)
        XCTAssertEqual(windowTarget?.target.frame, window.bounds)
        // Its reserved regions from iOS 27.1, each keeping its identity from one sample to the next
        if #available(iOS 27.1, *) {
            let regions = try XCTUnwrap(update.regions)
            let again = OwnerUpdateIOS.sample(controller: route, view: view, session: sessionView).regions
            XCTAssertEqual(again?.map(\.id), regions.map(\.id))
            // The divisions among them are the view's division regions, from its bounds' origin
            let origin = view.bounds.origin
            let divisions = (ReservedRegions.divisions(of: view) ?? []).map { $0.frame.offsetBy(dx: -origin.x, dy: -origin.y) }
            XCTAssertEqual(regions.filter { $0.kind == 0 }.map(\.frame), divisions)
        } else {
            XCTAssertNil(update.regions)
        }
        let margins = try XCTUnwrap(update.margins)
        XCTAssertEqual(margins.root, view.layoutMargins)
        XCTAssertEqual(margins.plain, UIView().layoutMargins)
        // The width UIKit keeps text to, not the route's guide, which its margins clamp: what a
        // hidden view 4000 wide with no margins gives under the window's root, as the probe read it
        XCTAssertEqual(view.readableContentGuide.layoutFrame.width, view.layoutMarginsGuide.layoutFrame.width)
        let probe = UIView(frame: CGRect(x: 0, y: 0, width: 4000, height: 10))
        probe.isHidden = true
        probe.insetsLayoutMarginsFromSafeArea = false
        probe.preservesSuperviewLayoutMargins = false
        probe.layoutMargins = .zero
        let root = try XCTUnwrap(view.window?.rootViewController?.view)
        root.addSubview(probe)
        probe.layoutIfNeeded()
        XCTAssertEqual(margins.readableWidth, probe.readableContentGuide.layoutFrame.width)
        XCTAssertGreaterThan(margins.readableWidth, view.bounds.width)
        XCTAssertLessThan(margins.readableWidth, 4000)
        probe.removeFromSuperview()
        let minimum = route.systemMinimumLayoutMargins
        XCTAssertEqual([margins.minimum.left, margins.minimum.right], [minimum.leading, minimum.trailing])
        // Each edge's bar region, its distance from that edge and its sides in order, as UIKit gives it
        if #available(iOS 27.1, *) {
            for (i, edge) in [UIRectEdge.top, .right, .bottom, .left].enumerated() {
                let u = view.edgeInsets(for: .bar(onEdge: edge, extent: 50)), region = try XCTUnwrap(update.barRegions[i])
                let (distance, sides) = edge == .top ? (u.top, (u.left, u.right)) : edge == .right ? (u.right, (u.top, u.bottom))
                    : edge == .bottom ? (u.bottom, (u.left, u.right)) : (u.left, (u.top, u.bottom))
                XCTAssertEqual(region, .init(distance: distance, sides: sides), "edge \(i)")
            }
        } else {
            XCTAssertTrue(update.barRegions.allSatisfy { $0 == nil }, "no bar region before iOS 27.1")
        }
    }

    /// An edge cover on a route's root, an owner by its block, pads nothing (LLP 1123 D3).
    func testAnOwnersRootTakesNoPaddingFromACover() throws {
        let session = try fixture()
        let (route, _) = try firstRoute(session)
        let children = Set(route.node.subviews.compactMap { ($0 as? NodeView)?.id })
        let batch = session.runtime.covers([(route.node.id, .edges(.init(top: 50, right: 0, bottom: 0, left: 0)))])
        XCTAssertNil(batch.error)
        XCTAssertEqual(batch.ops.filter { $0.op == .frame && children.contains($0.id) }.map(\.id), [], "the owner's root takes no padding from its cover")
    }

    /// Each route's update goes with its block (LLP 1123 D2), so its content root clears the band the update carries and its first box lies below the bars, where UIKit's safe area ends; with no update sent the
    /// band is unavailable and the content root clears none of it.
    func testARoutesUpdateGoesWithItsBlock() throws {
        var tops: [CGFloat] = []
        for sends in [true, false] {
            let session = try fixture(sends: sends)
            let (route, view) = try firstRoute(session)
            let safe = view.safeAreaInsets.top
            XCTAssertGreaterThan(safe, 0, "the route lies under bars")
            /// The top of the first box the route lays out, in its controller's view: its laid-out box, which its drawing
            /// may reach past (D13).
            func top() -> CGFloat? {
                var boxes: [UIView] = [route.node]
                while let box = boxes.first {
                    boxes.removeFirst()
                    let nodes = box.subviews.compactMap { $0 as? NodeView }
                    if let first = nodes.first(where: { $0.bounds.height > 0 }) { return first.convert(first.laidOutBox, to: view).minY }
                    boxes += nodes
                }
                return nil
            }
            if sends { until("the route's band reaches its layout") { (top() ?? 0) >= safe - 0.5 } }
            else { RunLoop.main.run(until: Date().addingTimeInterval(0.5)) }
            tops.append(try XCTUnwrap(top()))
            session.destroy()
            sessions.removeAll { $0 === session }
            window?.isHidden = true
        }
        XCTAssertLessThan(tops[1], tops[0], "with no update sent, the content root clears none of the band")
    }

    /// No cover pads a route under bars or insets its scrollers, which its content root and D14's writer do (LLP 1123,
    /// the amendment of 2026-11-29, "the insets model").
    func testNoCoverPadsARoute() throws {
        let session = try fixture()
        let (route, _) = try firstRoute(session)
        let host = session.presenter.navigationHost
        let ids = [route.node.id] + route.node.subviews.compactMap { ($0 as? NodeView)?.scrollView != nil ? ($0 as? NodeView)?.id : nil }
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        XCTAssertFalse(ids.contains { host.covers[$0] != nil }, "no cover pads the route or insets its scrollers")
    }

    /// A route's top scroller reaches under its bar, and D14's writer puts its content back below
    /// it from the kernel's terms: its scroll view runs to the route view's top, and its adjusted top inset is the band
    /// it lies under (LLP 1123 D13, D14).
    func testARoutesTopScrollerReachesUnderItsBarAndIsWritten() throws {
        ScrollInsetsIOS.foreignWrites = []
        let session = try fixture()
        let (_, view) = try firstRoute(session)
        let written = { () -> UIScrollView? in
            session.presenter.views.values.compactMap { v -> UIScrollView? in
                guard v.extras?.scrollTerms != nil, let sv = v.scrollView as? ScrollView, sv.writtenWhole, sv.isDescendant(of: view) else { return nil }
                return sv
            }.min { $0.convert($0.bounds, to: view).minY < $1.convert($1.bounds, to: view).minY }
        }
        until("a scroller of the route is written") { written() != nil }
        let sv = try XCTUnwrap(written())
        XCTAssertGreaterThan(view.safeAreaInsets.top, 0, "the route lies under a bar")
        XCTAssertEqual(sv.convert(sv.bounds, to: view).minY, 0, accuracy: 0.5, "it reaches the route view's top")
        XCTAssertEqual(sv.adjustedContentInset.top, view.safeAreaInsets.top, accuracy: 0.5, "its content starts below the bar")
        // The writer holds it: no other setter wrote what it holds as the route settled, and one that does is reported,
        // by the writer and by a hatch's check against what the writer wrote
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        XCTAssertEqual(ScrollInsetsIOS.foreignWrites, [], "only the writer writes a scroller it holds")
        let node = try XCTUnwrap((sv as? ScrollView)?.scrollingNode), owned = { session.presenter.scrollOwnedChanges(node) }
        XCTAssertFalse(owned().contains("contentInset") || owned().contains("contentInsetAdjustmentBehavior"), "\(owned())")
        sv.contentInset.bottom += 1
        XCTAssertEqual(ScrollInsetsIOS.foreignWrites, ["contentInset"])
        XCTAssertTrue(owned().contains("contentInset"), "\(owned())")
        ScrollInsetsIOS.foreignWrites = []
    }

    /// A scroller's rows are among its writer's inputs, so a new row writes it again with the terms
    /// it holds; and the writer lets the scroll view go as the kernel withdraws its terms, giving back what its first
    /// write found with CSS `scrollTop` kept, until the next terms claim it again (LLP 1123 D14).
    func testAScrollersRowsWriteItAgainAndAWithdrawalGivesItBack() throws {
        let session = try fixture()
        let (_, view) = try firstRoute(session)
        let p = session.presenter
        let written = {
            p.views.values.first { $0.extras?.scrollTerms != nil && ($0.scrollView as? ScrollView)?.writtenWhole == true && $0.isDescendant(of: view) }
        }
        until("a scroller of the route is written") { written() != nil }
        let node = try XCTUnwrap(written()), sv = try XCTUnwrap(node.scrollView as? ScrollView)
        let terms = try XCTUnwrap(node.extras?.scrollTerms), base = try XCTUnwrap(sv.baseline)
        XCTAssertEqual(base.adjustment, .never, "the claim finds the policy it was made with: no other writer changed it first")
        // A new authored top row, its terms unchanged
        let top = sv.contentInset.top
        var style = node.style
        style["scroll_content_inset_top"] = .number(20)
        node.applyStyle(style)
        XCTAssertEqual(sv.contentInset.top, top + 20, accuracy: 0.5, "the new row writes it again")
        // The kernel withdraws its terms
        let scrollTop = sv.contentOffset.y + sv.adjustedContentInset.top
        var withdrawn = BatchOp(op: .unknown, nodeID: node.id)
        withdrawn.payload = ["op": "scrollTerms", "id": node.id]
        p.owners.applied(withdrawn)
        XCTAssertFalse(sv.writtenWhole, "the writer lets it go")
        XCTAssertNil(sv.rewrite)
        XCTAssertEqual(node.reach, .zero, "it reaches nothing")
        XCTAssertEqual(sv.frame, node.bounds, "its scroll view lies at its box")
        XCTAssertEqual(ScrollInsetsIOS.Baseline(of: sv), base, "it holds what the writer found")
        XCTAssertEqual(sv.contentOffset.y + sv.adjustedContentInset.top, scrollTop, accuracy: 0.5, "CSS scrollTop is kept")
        // Its terms come back
        node.more.scrollTerms = terms
        node.writeKeptTerms()
        XCTAssertTrue(sv.writtenWhole, "the next terms claim it again")
        XCTAssertEqual(sv.contentInset.top, top + 20, accuracy: 0.5)
        XCTAssertEqual(sv.contentOffset.y + sv.adjustedContentInset.top, scrollTop, accuracy: 0.5)
    }

    /// CSS `scrollTop` 0 is a written scroller's top at rest, past the inset D14's writer gives it:
    /// an authored `scrollTop` scrolls its content that far past its start, measured as the writer keeps it, though the
    /// write collapses the large title the route's bar follows it with and the band it reaches under shrinks (LLP 1123
    /// D14).
    func testAnAuthoredScrollTopIsMeasuredFromTheScrollersStart() throws {
        let session = try fixture()
        let (_, view) = try firstRoute(session)
        let p = session.presenter
        let written = {
            p.views.values.first { $0.extras?.scrollTerms != nil && ($0.scrollView as? ScrollView)?.writtenWhole == true && $0.isDescendant(of: view) }
        }
        until("a scroller of the route is written") { written() != nil }
        let node = try XCTUnwrap(written()), sv = try XCTUnwrap(node.scrollView as? ScrollView)
        let scrolled = { sv.contentOffset.y + sv.adjustedContentInset.top }, band = sv.adjustedContentInset.top
        XCTAssertGreaterThan(band, 0, "the writer insets it below the band it reaches under")
        XCTAssertEqual(scrolled(), 0, accuracy: 0.5, "it rests at its start")
        XCTAssertEqual(sv.contentOffset.y + node.scrollTopInset(sv), 0, accuracy: 0.5, "where `scrollTop` is 0")
        p.apply(wireBatch([["op": "props", "id": Int(node.id), "set": ["scrollTop": "40"]]]))
        until("the write lands 40 past the start") { abs(scrolled() - 40) <= 0.5 && !Agent(session: session).nativeInFlight() }
        XCTAssertEqual(sv.contentOffset.y + node.scrollTopInset(sv), 40, accuracy: 0.5, "and `scrollTop` reads 40")
        XCTAssertLessThan(sv.adjustedContentInset.top, band, "the large title collapsed with it")
    }

    /// The title follows its scroller and UIKit places its indicator while the title is large (LLP 1123 D14).
    func testUIKitOwnsALargeTitlesScrollIndicator() throws {
        let session = try fixture()
        let (route, view) = try firstRoute(session)
        let node = try XCTUnwrap(route.collapseScroll, "the route collapses its title with a scroller")
        let sv = try XCTUnwrap(node.scrollView as? ScrollView)
        let bar = try XCTUnwrap(route.navigationController?.navigationBar), window = try XCTUnwrap(view.window)
        until("the scroller is written") { sv.writtenWhole }
        XCTAssertEqual(route.navigationItem.largeTitleDisplayMode, .always, "the fixture's first route shows its title large")
        let depth = try XCTUnwrap(node.inlineTitleDepth)
        let barBottom = { bar.convert(bar.bounds, to: window).maxY - sv.convert(sv.bounds, to: window).minY }
        XCTAssertGreaterThan(barBottom(), depth + 1, "the title shows large, its bar deeper than the inline one")
        XCTAssertTrue(sv.automaticallyAdjustsScrollIndicatorInsets)
        XCTAssertEqual(sv.verticalScrollIndicatorInsets, .zero)
    }

    /// A call the runtime refuses changes nothing, so what it carried, blocks and updates, is told again at the next
    /// telling (LLP 1123 D2): here a view change the runtime refuses for its empty size, which carries every block, the
    /// owners' updates and the session's, as the first telling to a new runtime does.
    func testWhatARefusedCallCarriedIsToldAgain() throws {
        let session = try fixture()
        let owners = session.presenter.owners
        owners.reset {}
        let records = owners.takeChanges(), told = owners.told.keys.sorted()
        XCTAssertFalse(told.isEmpty, "the take tells the routes' blocks")
        XCTAssertFalse(owners.toldUpdates.isEmpty, "and their owners' updates")
        var change = Runtime.ViewChange()
        change.size = .zero
        change.blocks = records
        XCTAssertTrue(session.view(change), "the runtime refuses the change whole")
        owners.callRefused()
        XCTAssertTrue(owners.told.isEmpty && owners.toldUpdates.isEmpty, "the runtime was told none of it")
        XCTAssertEqual(owners.takeChanges().count, records.count, "the next take tells it all again")
        XCTAssertEqual(owners.told.keys.sorted(), told)
    }

    /// The session's update is the session view's in the document's space (LLP 1123 D2): its band is the safe area
    /// where the document takes the whole view, as under the fixture's native container; its chain starts at the
    /// controller holding the session view, the window's root a relation; the keyboard and the regions are where a
    /// person sees them, the page scrolled or not, their margins scaled with the viewport and kept where wider than the
    /// region, as Split View clips one; it reports no window map; and the kernel takes it.
    func testTheSessionsUpdateIsTheSessionViewsInTheDocument() throws {
        let session = try fixture()
        let view = try XCTUnwrap(sessionView), p = session.presenter
        let edges = { (i: UIEdgeInsets) in OwnerUpdateWire.Edges(top: i.top, right: i.right, bottom: i.bottom, left: i.left) }
        // A safe area with no two edges alike, whatever the window gives
        let host = try XCTUnwrap(window?.rootViewController)
        host.additionalSafeAreaInsets = UIEdgeInsets(top: 40, left: 12, bottom: 30, right: 8)
        host.view.layoutIfNeeded()
        view.layoutIfNeeded()
        XCTAssertEqual(p.viewport.convert(p.viewport.bounds.inset(by: p.pageMargins), to: view), view.bounds, "the document takes the whole view")
        let update = p.sessionUpdate(of: view)
        XCTAssertGreaterThanOrEqual(view.safeAreaInsets.top, 40)
        XCTAssertEqual(update.band, edges(view.safeAreaInsets))
        XCTAssertEqual(update.chain.first?.target.id, TargetIds.id(of: host.view), "the hosting controller's view")
        XCTAssertEqual(update.relations.first { $0.relation == OwnerUpdateIOS.Relation.session }?.target.id, TargetIds.id(of: view))
        // The page names no `interactive-widget`: UIKit's own behavior, sent as `resizes-content`
        XCTAssertEqual(p.keyboardPolicy, "resizes-content")
        XCTAssertEqual(update.keyboardPolicy, .resizesContent)
        XCTAssertNotNil(update.configuration)
        XCTAssertNil(session.runtime.ownerReports(session: update.encode()).error)
        XCTAssertNil(update.windowMap)
        // The conversion the keyboard and the regions take puts the viewport's visible origin at the document's, the
        // page scrolled or not
        for offset in [CGFloat(0), 30] {
            p.viewport.contentOffset.y = offset
            XCTAssertEqual(p.viewport.bounds.minY, offset, "the page scrolled")
            let seen = p.documentRect(CGRect(origin: p.viewport.convert(p.viewport.bounds.origin, to: nil), size: CGSize(width: 10, height: 10)), from: nil)
            XCTAssertEqual(seen.origin.x, -p.pageMargins.left, accuracy: 0.01)
            XCTAssertEqual(seen.origin.y, -p.pageMargins.top, accuracy: 0.01)
        }
        p.viewport.contentOffset.y = 0
        // A region's frame and margins scale with the viewport: under the agent's explicit size at half scale, twice
        // the session view's points, its four margins unalike
        let region = ReservedRegions.Region(id: 1, kind: 1, frame: CGRect(x: 40, y: 100, width: 60, height: 20),
                                            margins: UIEdgeInsets(top: 2, left: 4, bottom: 6, right: 8), active: true)
        XCTAssertEqual(p.documentRegion(region, of: view).margins, .init(top: 2, right: 8, bottom: 6, left: 4))
        p.viewport.transform = CGAffineTransform(scaleX: 0.5, y: 0.5)
        let scaled = p.documentRegion(region, of: view)
        p.viewport.transform = .identity
        XCTAssertEqual(scaled.frame.size, CGSize(width: 120, height: 40))
        XCTAssertEqual(scaled.margins, .init(top: 4, right: 16, bottom: 12, left: 8))
        // A region narrower than its margins keeps them, and the kernel takes it: iPhone Duo's Split View clips the
        // division region at the window's edge, 13.5 points of it in the 469-point window with UIKit's margins of 20
        let clipped = ReservedRegions.Region(id: 2, kind: 0, frame: CGRect(x: view.bounds.width - 13.5, y: 0, width: 13.5, height: view.bounds.height),
                                             margins: UIEdgeInsets(top: 0, left: 20, bottom: 0, right: 20), active: false)
        var split = update
        split.regions = [p.documentRegion(clipped, of: view)]
        XCTAssertEqual(split.regions?.first?.margins, .init(top: 0, right: 20, bottom: 0, left: 20))
        let taken = session.runtime.ownerReports(session: split.encode())
        XCTAssertFalse(taken.refused, taken.error ?? "")
        // A controller between the window's root and the session view holds it: its view begins the chain
        let child = UIViewController()
        host.addChild(child)
        host.view.addSubview(child.view)
        child.didMove(toParent: host)
        child.view.addSubview(view)
        let held = p.sessionUpdate(of: view)
        XCTAssertEqual(held.chain.first?.target.id, TargetIds.id(of: child.view))
        XCTAssertEqual(held.chain.dropFirst().first?.target.id, TargetIds.id(of: host.view))
        XCTAssertEqual(held.relations.first { $0.relation == OwnerUpdateIOS.Relation.root }?.target.id, TargetIds.id(of: host.view))
        host.view.addSubview(view)
        // A view out of a window with no controller: no keyboard, configuration or regions, no chain, and the session
        // view still a relation
        let alone = p.sessionUpdate(of: UIView())
        XCTAssertEqual(alone.keyboard, .unreported)
        XCTAssertNil(alone.configuration)
        XCTAssertNil(alone.regions)
        XCTAssertTrue(alone.chain.isEmpty)
        XCTAssertEqual(alone.relations.map(\.relation), [OwnerUpdateIOS.Relation.session])
    }

    /// The band is how far the unsafe area reaches into the document: the safe area where the document takes the whole
    /// view, none where it is the safe area, and what a scaled document's own space holds of it.
    func testTheSessionsBandIsTheUnsafeAreaInTheDocument() {
        let whole = CGRect(x: 0, y: 0, width: 400, height: 800), safe = whole.inset(by: UIEdgeInsets(top: 40, left: 12, bottom: 30, right: 8))
        XCTAssertEqual(Presenter.sessionEdges(page: whole, whole: whole, safe: safe, scale: 3).band, .init(top: 40, right: 8, bottom: 30, left: 12))
        XCTAssertEqual(Presenter.sessionEdges(page: safe, whole: whole, safe: safe, scale: 3).band, .zero)
        // The agent's explicit size at half scale: the same safe area holds twice the document's points
        let scaled = CGRect(x: 0, y: 0, width: 800, height: 1600), safeScaled = scaled.inset(by: UIEdgeInsets(top: 80, left: 24, bottom: 60, right: 16))
        XCTAssertEqual(Presenter.sessionEdges(page: scaled, whole: scaled, safe: safeScaled, scale: 3).band, .init(top: 80, right: 16, bottom: 60, left: 24))
    }

    /// The session's margins are the band the page is fitted inside of (LLP 1123 D13): the safe area where the page is
    /// its safe area, none where the page covers the view, and none at the foot where the keys end the page above the
    /// home indicator under `resizes-content`, since reach past the page would go under the keys.
    func testTheSessionsMarginsAreTheBandThePageIsFittedInside() {
        let whole = CGRect(x: 0, y: 0, width: 400, height: 800), safe = whole.inset(by: UIEdgeInsets(top: 40, left: 12, bottom: 30, right: 8))
        XCTAssertEqual(Presenter.sessionEdges(page: safe, whole: whole, safe: safe, scale: 3).margins, .init(top: 40, right: 8, bottom: 30, left: 12))
        XCTAssertEqual(Presenter.sessionEdges(page: whole, whole: whole, safe: safe, scale: 3).margins, .zero)
        let keyed = CGRect(x: safe.minX, y: safe.minY, width: safe.width, height: 400 - safe.minY)
        XCTAssertEqual(Presenter.sessionEdges(page: keyed, whole: whole, safe: safe, scale: 3).margins, .init(top: 40, right: 8, bottom: 0, left: 12))
        let covered = CGRect(x: 0, y: 0, width: 400, height: 400)
        XCTAssertEqual(Presenter.sessionEdges(page: covered, whole: whole, safe: safe, scale: 3).margins, .zero)
    }

    func testFittingAScaledPageNeverReportsBothAMarginAndABandOnOneEdge() throws {
        let session = try fixture()
        let whole = CGRect(x: -12, y: -40, width: 420, height: 870)
        let safe = CGRect(x: 0, y: 0, width: 400, height: 800)
        // Converting the same edge through a transform can leave the page just outside the safe rectangle.
        let page = safe.insetBy(dx: -0.000001, dy: -0.000001)
        let fitted = Presenter.sessionEdges(page: page, whole: whole, safe: safe, scale: 3)
        XCTAssertEqual(fitted.band, .zero)
        XCTAssertEqual(fitted.margins.top, 40, accuracy: 0.00001)
        XCTAssertEqual(fitted.margins.right, 8, accuracy: 0.00001)
        XCTAssertEqual(fitted.margins.bottom, 30, accuracy: 0.00001)
        XCTAssertEqual(fitted.margins.left, 12, accuracy: 0.00001)
        var update = SessionUpdateWire()
        update.band = fitted.band
        update.margins = fitted.margins
        XCTAssertNil(session.runtime.ownerReports(session: update.encode()).error)

        let partial = Presenter.sessionEdges(page: safe.insetBy(dx: -2, dy: -1), whole: whole, safe: safe, scale: 3)
        XCTAssertEqual(partial.band, .init(top: 1, right: 2, bottom: 1, left: 2))
        XCTAssertEqual(partial.margins, .zero)
    }

    func testTheKernelTakesAnEncodedUpdateAndRefusesATruncatedOne() throws {
        let session = try fixture()
        let (route, view) = try firstRoute(session)
        let update = OwnerUpdateIOS.sample(controller: route, view: view, session: sessionView)
        // The margins alone, which move no content root before activation
        let margins = OwnerUpdateIOS(margins: update.margins).encode()
        XCTAssertNil(session.runtime.ownerReports(updates: [(route.node.id, margins)]).error)
        let truncated = margins.prefix(margins.count - 1)
        XCTAssertNotNil(session.runtime.ownerReports(updates: [(route.node.id, Data(truncated))]).error)
        // And the whole sample, its chain and relations with it, which the kernel decodes alike
        XCTAssertNil(session.runtime.ownerReports(updates: [(route.node.id, update.encode())]).error)
    }

    /// The session's update encodes as the kernel does (`a_session_update_encodes_to_the_hosts_golden_bytes` pins the
    /// kernel's bytes for the same update, every field present and no two edges alike), rides the reports' records as
    /// kind 29 after owners' updates and registrations, and is taken, refused truncated or followed by a byte.
    func testTheSessionsUpdateEncodesAsTheKernelsAndRidesTheReports() throws {
        let target = { (id: UInt64, generation: UInt64, insets: OwnerUpdateWire.Edges?) in
            OwnerUpdateWire.Target(id: id, generation: generation, insets: insets, frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        }
        var update = SessionUpdateWire()
        update.band = .init(top: 59, right: 1, bottom: 34, left: 2)
        update.chain = [(target(11, 2, .init(top: 59, right: 0, bottom: 34, left: 0)), 4)] // `Kind::Navigation`
        update.relations = [(3, target(12, 1, nil))] // `Relation::Window`
        update.keyboard = .shown(frame: CGRect(x: 0, y: 516, width: 402, height: 358), docked: true)
        update.keyboardPolicy = .resizesVisual
        update.windowMap = CGAffineTransform(a: 1, b: 0, c: 0, d: 1, tx: 0, ty: 20)
        update.configuration = 7
        update.regions = [.init(id: 5, kind: 1, frame: CGRect(x: 10, y: 20, width: 30, height: 40), margins: .init(top: 1, right: 2, bottom: 3, left: 4), active: true)]
        let bytes = update.encode()
        XCTAssertEqual(bytes.map { String(format: "%02x", $0) }.joined(), "00006c420000803f0000084200000040010000000b0000000000000002000000000000000100006c420000000000000842000000000100000000000000000000c94300805a440401000000030c000000000000000100000000000000000100000000000000000000c94300805a440200000000000001440000c9430000b3430102010000803f00000000000000000000803f000000000000a0410107000000000000000101000000050000000000000001000020410000a0410000f041000020420000803f0000004000004040000080400100000000000000000000000000000000")
        // Its record follows the owners' updates and the registrations, each framed by its view, kind and length
        let owner = Data([1, 2, 3]), registration = Data([4, 5])
        let records = Runtime.reportRecords(updates: [(7, owner)], registrations: [registration], session: bytes)
        let words = { (data: Data) in (0..<data.count / 4).map { i in data.withUnsafeBytes { UInt32(littleEndian: $0.loadUnaligned(fromByteOffset: i * 4, as: UInt32.self)) } } }
        XCTAssertEqual(words(records.prefix(12)), [7, 21, 3])
        XCTAssertEqual(records.subdata(in: 12..<15), owner)
        XCTAssertEqual(words(records.subdata(in: 15..<27)), [0, 22, 2])
        XCTAssertEqual(records.subdata(in: 27..<29), registration)
        XCTAssertEqual(words(records.subdata(in: 29..<41)), [0, 29, UInt32(bytes.count)])
        XCTAssertEqual(records.suffix(from: 41), bytes)
        let session = try fixture()
        XCTAssertNil(session.runtime.ownerReports(session: bytes).error)
        XCTAssertNotNil(session.runtime.ownerReports(session: bytes.prefix(bytes.count - 1)).error, "a truncated update")
        XCTAssertNotNil(session.runtime.ownerReports(session: bytes + Data([0])).error, "an update followed by a byte")
        XCTAssertNil(session.runtime.ownerReports(session: SessionUpdateWire().encode()).error, "no optional field")
        // And beside an owner's update and a registration, in one call the kernel takes whole
        let (route, view) = try firstRoute(session)
        let margins = OwnerUpdateIOS(margins: OwnerUpdateIOS.sample(controller: route, view: view, session: sessionView).margins).encode()
        let map = ExactNativeTarget.encode(name: "map", target: target(21, 1, .init(top: 30, right: 0, bottom: 0, left: 0)))
        XCTAssertNil(session.runtime.ownerReports(updates: [(route.node.id, margins)], registrations: [map], session: bytes).error)
    }

    func testARegistrationRefusesAnInvalidOrTakenNameAndFreesItWhenDisposed() throws {
        let session = try fixture()
        let (map, other) = (UIView(), UIView())
        XCTAssertThrowsError(try ExactNativeTarget.register(name: "Map", view: map, in: session)) {
            XCTAssertEqual($0 as? ExactNativeTarget.Refusal, .invalidName("Map"))
        }
        let held = try ExactNativeTarget.register(name: "map", view: map, in: session)
        XCTAssertThrowsError(try ExactNativeTarget.register(name: "map", view: other, in: session)) {
            XCTAssertEqual($0 as? ExactNativeTarget.Refusal, .taken("map"))
        }
        held.dispose()
        var again: ExactNativeTarget? = try ExactNativeTarget.register(name: "map", view: other, in: session)
        XCTAssertNotNil(again)
        // Dropping a registration frees its name too
        again = nil
        XCTAssertNoThrow(try ExactNativeTarget.register(name: "map", view: map, in: session))
    }

    func testTheKernelTakesARegistrationAndRefusesATruncatedOne() throws {
        let session = try fixture()
        let target = OwnerUpdateIOS.wire(OwnerUpdateIOS.target(window))
        let record = ExactNativeTarget.encode(name: "map", target: target)
        XCTAssertNil(session.runtime.ownerReports(registrations: [record]).error)
        XCTAssertNil(session.runtime.ownerReports(registrations: [ExactNativeTarget.encode(name: "map", target: nil)]).error)
        XCTAssertNotNil(session.runtime.ownerReports(registrations: [Data(record.prefix(record.count - 1))]).error)
    }

    func testTheReadableWidthIsReadInTheOwnersWindowAndIsNoStray() throws {
        let session = try fixture()
        let (route, view) = try firstRoute(session)
        let width = OwnerUpdateIOS.sample(controller: route, view: view, session: nil).margins?.readableWidth
        // A session view in no window, where a view reads 0: the owner view hosts the read instead
        let elsewhere = UIView()
        XCTAssertEqual(OwnerUpdateIOS.sample(controller: route, view: view, session: elsewhere).margins?.readableWidth, width)
        XCTAssertNil(ReadableWidthIOS.view(in: elsewhere))
        // In the session view, the measuring view is the session's: the agreement walk counts no more
        // strays after it than before
        let strays = { () throws -> Int in
            let agreement = try XCTUnwrap(Agent(session: session).agreement(limit: 64)["agreement"] as? [String: Any])
            return (agreement["counts"] as? [String: Int])?["stray"] ?? 0
        }
        let before = try strays()
        _ = OwnerUpdateIOS.sample(controller: route, view: view, session: sessionView)
        XCTAssertNotNil(ReadableWidthIOS.view(in: try XCTUnwrap(sessionView)))
        XCTAssertEqual(try strays(), before)
    }

    func testAnOwnerOutOfAWindowHasNoBandMarginsOrSegments() {
        let controller = UIViewController()
        let update = OwnerUpdateIOS.sample(controller: controller, view: controller.view, session: nil)
        XCTAssertNil(update.band)
        XCTAssertNil(update.margins)
        XCTAssertNil(update.segments)
        XCTAssertTrue(update.barRegions.allSatisfy { $0 == nil })
        XCTAssertEqual(update.chain.count, 1)
        XCTAssertNil(update.chain[0].target.insets)
        XCTAssertNil(update.chain[0].target.frame)
        XCTAssertNil(update.chrome)
        XCTAssertNil(update.windowMap)
        XCTAssertNil(update.configuration)
        XCTAssertNil(update.regions)
        XCTAssertEqual(update.keyboard, .unreported)
    }

    /// D8 and D11: UIKit moves the root's margins one for one with Exact's contribution, which the update takes off, as
    /// it does the band's.
    func testTheRootsMarginsAreTheirsLessExactsContribution() throws {
        let session = try fixture()
        let (route, _) = try firstRoute(session)
        let root = try XCTUnwrap(window?.rootViewController)
        let before = try XCTUnwrap(OwnerUpdateIOS.sample(controller: root, view: root.view, session: nil).margins).root
        let given = root.view.layoutMargins
        let ledger = ContributionsIOS.of(root)
        let identity = ContributionsIOS.Identity(node: route.node.id, operation: .additionalInsets)
        ledger.set(identity, UIEdgeInsets(top: 0, left: 20, bottom: 10, right: 0), generation: 1)
        let update = OwnerUpdateIOS.sample(controller: root, view: root.view, session: nil)
        XCTAssertEqual(root.view.layoutMargins.left, given.left + 20, accuracy: 0.5, "UIKit moves the margin with the contribution")
        XCTAssertEqual(root.view.layoutMargins.bottom, given.bottom + 10, accuracy: 0.5)
        let after = try XCTUnwrap(update.margins).root
        XCTAssertEqual(after.left, before.left, accuracy: 0.5, "the update takes it off")
        XCTAssertEqual(after.bottom, before.bottom, accuracy: 0.5)
        XCTAssertEqual(after.top, before.top, accuracy: 0.5)
        ledger.set(identity, nil, generation: 2)
        ledger.apply()
    }

    func testTheKernelTakesAWindowRootsUpdateUnderANegativeContribution() throws {
        // The window's root under Exact's write past its insets reads below 0, its margins with it
        let session = try fixture()
        let (route, _) = try firstRoute(session)
        let root = try XCTUnwrap(window?.rootViewController)
        let ledger = ContributionsIOS.of(root)
        let identity = ContributionsIOS.Identity(node: route.node.id, operation: .additionalInsets)
        ledger.set(identity, UIEdgeInsets(top: -(root.view.safeAreaInsets.top + 40), left: 0, bottom: 0, right: 0), generation: 1)
        let update = OwnerUpdateIOS.sample(controller: root, view: root.view, session: nil)
        XCTAssertEqual(update.band?.top, -40)
        let batch = session.runtime.ownerReports(updates: [(route.node.id, update.encode())])
        XCTAssertNil(batch.error, "\(update.margins.map { "margins \($0)" } ?? "no margins")")
        ledger.set(identity, nil, generation: 2)
        ledger.apply()
    }

    /// A controller in a tab controller reads that controller's content guide as `tab-content` (D9): the
    /// guide's edges' distances from the tab controller's view, which clear its tab bar, under the guide's
    /// identity and with that view's frame in its window.
    func testATabControllersContentGuideIsTheTabContentTarget() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("UIKit has the tab content guide from iOS 26") }
        let scene = hostedWindowScene()
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        let tabs = UITabBarController(), inner = UIViewController()
        tabs.viewControllers = [UINavigationController(rootViewController: inner)]
        window.rootViewController = tabs
        window.makeKeyAndVisible()
        self.window = window
        window.layoutIfNeeded()
        let update = OwnerUpdateIOS.sample(controller: inner, view: inner.view, session: nil)
        let content = try XCTUnwrap(update.relations.first { $0.relation == OwnerUpdateIOS.Relation.tabContent }?.target)
        let guide = tabs.contentLayoutGuide
        XCTAssertEqual(content.id, TargetIds.id(of: guide))
        XCTAssertEqual(content.frame, window.convert(tabs.view.bounds, from: tabs.view))
        let insets = try XCTUnwrap(content.insets)
        let (frame, bounds) = (guide.layoutFrame, tabs.view.bounds)
        XCTAssertEqual(insets, UIEdgeInsets(top: frame.minY, left: frame.minX, bottom: bounds.maxY - frame.maxY, right: bounds.maxX - frame.maxX))
        // It clears the tab bar, above the tab view's own safe bottom
        XCTAssertGreaterThan(insets.bottom, tabs.view.safeAreaInsets.bottom, "guide \(frame), tab bar \(tabs.tabBar.frame)")
        // And the chrome says whether the tab controller's sidebar is available
        if #available(iOS 27.0, *) { XCTAssertEqual(update.chrome?.sidebarAvailable, tabs.sidebar.isAvailable) }
    }

    /// A scrolled owner's window map starts at its bounds' origin, where its block's space does, so the
    /// block's top left maps to the view's top left in its window whatever it scrolled to.
    func testAScrolledOwnersWindowMapStartsAtItsBoundsOrigin() throws {
        let scene = hostedWindowScene()
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        let controller = UIViewController(), scroll = UIScrollView(frame: CGRect(x: 10, y: 80, width: 300, height: 400))
        scroll.contentInsetAdjustmentBehavior = .never
        scroll.contentSize = CGSize(width: 300, height: 2000)
        controller.view.addSubview(scroll)
        window.rootViewController = controller
        window.makeKeyAndVisible()
        self.window = window
        scroll.contentOffset = CGPoint(x: 0, y: 100)
        let map = try XCTUnwrap(OwnerUpdateIOS.sample(controller: controller, view: scroll, session: nil).windowMap)
        let top = CGPoint.zero.applying(map), frame = scroll.convert(scroll.bounds, to: nil)
        XCTAssertEqual(top.x, frame.minX, accuracy: 0.01)
        XCTAssertEqual(top.y, frame.minY, accuracy: 0.01)
    }

    /// A route's configuration stays while nothing of it changes and moves when its navigation bar
    /// hides, coming back when the bar does (D9, "Moving edges").
    func testARoutesConfigurationMovesWithItsBars() throws {
        let session = try fixture()
        let (route, view) = try firstRoute(session)
        let navigation = try XCTUnwrap(route.navigationController)
        let sample = { OwnerUpdateIOS.sample(controller: route, view: view, session: self.sessionView).configuration }
        let first = try XCTUnwrap(sample())
        XCTAssertEqual(sample(), first)
        navigation.setNavigationBarHidden(!navigation.isNavigationBarHidden, animated: false)
        XCTAssertNotEqual(sample(), first)
        navigation.setNavigationBarHidden(!navigation.isNavigationBarHidden, animated: false)
        XCTAssertEqual(sample(), first)
    }

    /// A tab's configuration moves when its tab bar hides through `setTabBarHidden`, which on iPadOS's
    /// floating tab bar leaves `tabBar.isHidden` as it was (D9, "Moving edges").
    func testATabsConfigurationMovesWithItsTabBar() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a configuration is a window's") }
        guard #available(iOS 18, *) else { throw XCTSkip("setTabBarHidden is iOS 18's") }
        let window = UIWindow(windowScene: scene)
        window.frame = scene.coordinateSpace.bounds
        let tab = UIViewController(), tabs = UITabBarController()
        tab.tabBarItem = UITabBarItem(title: "One", image: nil, tag: 0)
        tabs.viewControllers = [tab, UIViewController()]
        window.rootViewController = tabs
        window.makeKeyAndVisible()
        self.window = window
        tabs.view.layoutIfNeeded()
        let sample = { OwnerUpdateIOS.sample(controller: tab, view: tab.view, session: nil).configuration }
        let first = try XCTUnwrap(sample())
        tabs.setTabBarHidden(true, animated: false)
        XCTAssertNotEqual(sample(), first, "hidden, tabBar.isHidden \(tabs.tabBar.isHidden)")
        tabs.setTabBarHidden(false, animated: false)
        XCTAssertEqual(sample(), first)
    }

    func testATargetsIdentityIsItsViewsForLife() {
        let (a, b) = (UIView(), UIView())
        XCTAssertEqual(TargetIds.id(of: a), TargetIds.id(of: a))
        XCTAssertNotEqual(TargetIds.id(of: a), TargetIds.id(of: b))
        // A view made after another is freed, perhaps at its address, is a new target
        var ids: Set<UInt64> = []
        for _ in 0..<100 { autoreleasepool { ids.insert(TargetIds.id(of: UIView())) } }
        XCTAssertEqual(ids.count, 100)
    }

    func testASplitsColumnIsBothNavigationAndColumnAndAPresentedChainEndsAtIt() throws {
        let scene = hostedWindowScene()
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        // Regular width, so UIKit shows both columns rather than collapsing them
        window.traitOverrides.horizontalSizeClass = .regular
        let split = UISplitViewController(style: .doubleColumn), inner = UIViewController()
        split.setViewController(UIViewController(), for: .primary)
        split.setViewController(inner, for: .secondary)
        window.rootViewController = split
        window.makeKeyAndVisible()
        self.window = window
        window.layoutIfNeeded()
        let update = OwnerUpdateIOS.sample(controller: inner, view: inner.view, session: nil)
        let kind = OwnerUpdateIOS.Kind.self
        XCTAssertEqual(update.chain.map(\.kinds), [0, kind.navigation | kind.column, kind.split])
        XCTAssertEqual(update.relations.first { $0.relation == OwnerUpdateIOS.Relation.root }?.target.id, TargetIds.id(of: split.view))
        XCTAssertNil(update.relations.first { $0.relation == OwnerUpdateIOS.Relation.tabContent }, "no tab controller contains it")
        // Its chrome: no sidebar outside a tab controller, and the vertical bar's edge from iOS 27.1,
        // unspecified where the device places none
        XCTAssertNil(update.chrome?.sidebarAvailable)
        if #available(iOS 27.1, *) {
            XCTAssertEqual(update.chrome?.verticalBarEdge == 0, !inner.view.traitCollection.placesVerticalBar)
        } else {
            XCTAssertNil(try XCTUnwrap(update.chrome).verticalBarEdge)
        }
        // A controller presented from it: a chain of one, and the presenter a relation
        let presented = UIViewController()
        split.present(presented, animated: false)
        let deadline = Date().addingTimeInterval(5)
        while presented.view.window == nil, Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
        let sheet = OwnerUpdateIOS.sample(controller: presented, view: presented.view, session: nil)
        XCTAssertEqual(sheet.chain.count, 1)
        let presenter = try XCTUnwrap(presented.presentingViewController?.view)
        XCTAssertEqual(sheet.relations.first { $0.relation == OwnerUpdateIOS.Relation.presenter }?.target.id, TargetIds.id(of: presenter))
        presented.dismiss(animated: false)
    }

    func testTheEncodingIsTheKernelsByteForByte() {
        // Written out field by field apart from the encoder, as the kernel's wire test writes it
        var update = OwnerUpdateIOS()
        update.band = UIEdgeInsets(top: 1, left: 4, bottom: 3, right: 2)
        update.chain = [.init(target: .init(id: 5, generation: 6, insets: nil), kinds: OwnerUpdateIOS.Kind.navigation)]
        update.relations = [.init(relation: OwnerUpdateIOS.Relation.window, target: .init(id: 7, generation: 1, insets: UIEdgeInsets(top: 8, left: 0, bottom: 0, right: 0),
                                                                                       frame: CGRect(x: 0, y: 0, width: 402, height: 874)))]
        update.margins = .init(root: UIEdgeInsets(top: 9, left: 12, bottom: 11, right: 10), plain: UIEdgeInsets(top: 8, left: 8, bottom: 8, right: 8),
                               minimum: UIEdgeInsets(top: 0, left: 16, bottom: 0, right: 16), readableWidth: 672,
                               corners: .init(size: CGSize(width: 402, height: 874), radii: [62, 62, 55, 8]))
        update.keyboard = .shown(.init(frame: CGRect(x: 0, y: 538, width: 402, height: 336), docked: true))
        update.barRegions = [nil, nil, .init(distance: 24, sides: (16, 8.5)), nil]
        update.chrome = .init(verticalBarEdge: 2, sidebarAvailable: false)
        update.windowMap = CGAffineTransform(a: 0.9, b: 0.1, c: 0.2, d: 0.8, tx: 5, ty: 62)
        update.configuration = 7
        update.regions = [.init(id: 11, kind: 0, frame: CGRect(x: 175, y: 0, width: 40, height: 844), margins: UIEdgeInsets(top: 0, left: 10, bottom: 0, right: 10), active: false)]
        update.paired = .some(CGRect(x: 16, y: 448, width: 370, height: 50))
        update.bounds = CGSize(width: 402, height: 874)
        var w = [UInt8]()
        func f(_ values: Float...) { for v in values { w += withUnsafeBytes(of: v.bitPattern.littleEndian, Array.init) } }
        func u32(_ v: UInt32) { w += withUnsafeBytes(of: v.littleEndian, Array.init) }
        func u64(_ v: UInt64) { w += withUnsafeBytes(of: v.littleEndian, Array.init) }
        w.append(1); f(1, 2, 3, 4)
        u32(0)
        u32(1); u64(5); u64(6); w.append(0); w.append(0); w.append(1 << 2)
        u32(1); w.append(3); u64(7); u64(1); w.append(1); f(8, 0, 0, 0); w.append(1); f(0, 0, 402, 874)
        w.append(1); f(9, 10, 11, 12); f(8, 8, 8, 8); w.append(1); f(0, 16, 0, 16); w.append(1); f(672); w.append(1); f(402, 874, 62, 62, 55, 8)
        w.append(2); f(0, 538, 402, 336); w.append(1)
        w.append(0)
        w += [0, 0, 1]; f(24, 16, 8.5); w.append(0)
        w += [1, 1, 2, 1, 0, 0, 0, 0] // the chrome: a trailing vertical bar, no sidebar, and no auxiliary area or overscan
        w.append(1); f(0.9, 0.1, 0.2, 0.8, 5, 62)
        w.append(1); u64(7)
        w.append(1); u32(1); u64(11); w.append(0); f(175, 0, 40, 844); f(0, 10, 0, 10); w.append(0)
        w += [1, 1]; f(16, 448, 370, 50)
        w.append(0)
        w.append(1); f(402, 874)
        XCTAssertEqual([UInt8](update.encode()), w)
        // The keyboard's state, after an empty update's band, lists and margins: 0 unreported, 1 dismissed
        XCTAssertEqual([UInt8](OwnerUpdateIOS().encode())[14], 0)
        XCTAssertEqual([UInt8](OwnerUpdateIOS(keyboard: .dismissed).encode())[14], 1)
        // A registration: the name's length and bytes, then the target after a presence byte
        let registration = ExactNativeTarget.encode(name: "map", target: .init(id: 9, generation: 2, insets: .init(top: 30, right: 0, bottom: 0, left: 0), frame: nil))
        w = [3] + Array("map".utf8) + [1]
        u64(9); u64(2); w.append(1); f(30, 0, 0, 0); w.append(0)
        XCTAssertEqual([UInt8](registration), w)
    }

    /// An owner's keyboard is its window's, as UIKit reports it, converted into the owner's view, whether or not the
    /// owner holds the editor; the session's view installs the window's sampler with its first keyboard editor, and
    /// the keyboard goes from the update once it hides (LLP 1123 D7).
    func testAnOwnersKeyboardIsItsWindowsInItsView() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "the software keyboard shows only for a scene window's editor") }
        let session = try fixture()
        let (route, view) = try firstRoute(session)
        let window = try XCTUnwrap(view.window), host = try XCTUnwrap(window.rootViewController)
        let field = UITextField(frame: CGRect(x: 20, y: 80, width: 180, height: 40))
        host.view.addSubview(field)
        session.presenter.keyboardPrompt = field
        var shown: CGRect?
        let observer = NotificationCenter.default.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main) { note in
            shown = (note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue
        }
        defer { NotificationCenter.default.removeObserver(observer) }
        XCTAssertTrue(field.becomeFirstResponder())
        until("the keyboard shows and is sampled") { shown != nil && KeyboardSampleIOS.existing(in: window)?.sample != nil }
        let keys = window.convert(try XCTUnwrap(shown), from: window.screen.coordinateSpace)
        let origin = view.bounds.origin
        let keyboard = try XCTUnwrap(OwnerUpdateIOS.sample(controller: route, view: view, session: sessionView).keyboard.shown)
        XCTAssertTrue(keyboard.docked)
        XCTAssertEqual(keyboard.frame.minY, view.convert(keys, from: window).minY - origin.y, accuracy: 0.5, "the route holds no editor and is told the keyboard")
        XCTAssertEqual(keyboard.frame.height, keys.height, accuracy: 0.5)
        field.resignFirstResponder()
        until("the update says the keyboard is dismissed") { OwnerUpdateIOS.sample(controller: route, view: view, session: sessionView).keyboard == .dismissed }
    }

    /// An owner the session's viewport scrolls reads the keyboard where it lies at the page's scroll offset zero, so its
    /// occupancy does not move with the page (LLP 1123 D3, "The session's allocation"; D7).
    func testAnOwnerThePageScrollsReadsItsKeyboardAtThePagesStart() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the software keyboard shows only for a scene window's editor") }
        let window = UIWindow(windowScene: scene)
        window.frame = scene.coordinateSpace.bounds
        let host = UIViewController(), owner = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        self.window = window
        let page = Viewport(frame: host.view.bounds)
        page.contentInsetAdjustmentBehavior = .never
        page.contentSize = CGSize(width: page.bounds.width, height: 1600)
        host.view.addSubview(page)
        host.addChild(owner)
        owner.view.frame = CGRect(x: 0, y: 0, width: page.bounds.width, height: 1600)
        page.addSubview(owner.view)
        owner.didMove(toParent: host)
        let field = UITextField(frame: CGRect(x: 20, y: 80, width: 180, height: 40))
        host.view.addSubview(field)
        KeyboardSampleIOS.install(in: window)
        XCTAssertTrue(field.becomeFirstResponder())
        until("the keyboard shows and is sampled") { (KeyboardSampleIOS.existing(in: window)?.sample?.frame.minY ?? .infinity) < window.bounds.maxY - 100 }
        let keys = { try XCTUnwrap(OwnerUpdateIOS.sample(controller: owner, view: owner.view, session: nil).keyboard.shown).frame }
        let resting = try keys()
        XCTAssertEqual(resting.minY, try XCTUnwrap(KeyboardSampleIOS.existing(in: window)?.sample).frame.minY, accuracy: 0.5)
        for offset in [100.0, 300.0] {
            page.contentOffset.y = offset
            XCTAssertEqual(try keys(), resting, "an update at page offset \(offset) reads the keyboard as at offset zero")
        }
        field.resignFirstResponder()
    }

    /// A sheet scaled behind the sheet over it reads the window's keyboard converted into its own view, where its own
    /// guide would end short of the keyboard (LLP 1123 D7, measured on the iPhone 18 Pro).
    func testAScaledSheetsKeyboardIsTheWindowsInItsView() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the software keyboard shows only for a scene window's editor") }
        let window = UIWindow(windowScene: scene)
        window.frame = scene.coordinateSpace.bounds
        let root = UIViewController(), under = UIViewController(), over = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        KeyboardSampleIOS.install(in: window)
        root.present(under, animated: false)
        under.present(over, animated: false)
        until("the lower sheet is scaled behind the upper") { under.view.window != nil && over.view.window != nil && under.view.convert(under.view.bounds, to: window).width < window.bounds.width - 1 }
        let field = UITextField(frame: CGRect(x: 20, y: 80, width: 180, height: 40))
        over.view.addSubview(field)
        var shown: CGRect?
        let observer = NotificationCenter.default.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main) { note in
            shown = (note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue
        }
        defer {
            NotificationCenter.default.removeObserver(observer)
            field.resignFirstResponder()
            root.dismiss(animated: false)
        }
        XCTAssertTrue(field.becomeFirstResponder())
        until("the keyboard shows and is sampled") { shown != nil && KeyboardSampleIOS.existing(in: window)?.sample != nil }
        let keys = window.convert(try XCTUnwrap(shown), from: window.screen.coordinateSpace)
        let keyboard = try XCTUnwrap(OwnerUpdateIOS.sample(controller: under, view: under.view, session: nil).keyboard.shown)
        let expected = under.view.convert(keys, from: window).offsetBy(dx: -under.view.bounds.minX, dy: -under.view.bounds.minY)
        XCTAssertEqual(keyboard.frame.minY, expected.minY, accuracy: 0.5)
        XCTAssertEqual(keyboard.frame.height, expected.height, accuracy: 0.5)
    }

    /// `Presenter.viewport` and `RouteController.contentViewport` take their visual-viewport keyboard insets through
    /// D14's writer, and the route writes no search-key safe-area contribution (LLP 1123 D7, D14).
    func testImplicitViewportsUseD14WriterAndSkipSearchKeyContributions() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "implicit viewports lay out in a scene window") }
        let ownerSession = try fixture()
        let ownerPresenter = ownerSession.presenter
        let ownerRoot = try XCTUnwrap(ownerPresenter.root.subviews.first as? NodeView)
        ownerPresenter.apply(wireBatch([["op": "props", "id": Int(ownerRoot.id), "set": ["interactiveWidget": "resizes-visual"]]]))
        let (ownerRouteSurface, ownerRouteView) = try firstRoute(ownerSession)
        let ownerRoute = try XCTUnwrap(ownerRouteSurface as? RouteController)
        ownerRoute.usesPageViewport = true
        ownerRoute.mount()
        ownerRouteView.layoutIfNeeded()

        #if EXACT_INSPECT
        ScrollInsetsIOS.foreignWrites = []
        #endif

        // Session viewport (`Presenter.setKeyboardInset`) when not fixed to a native container mount.
        ownerPresenter.hostDocument(fixed: false)
        ownerPresenter.setKeyboardInset(220)
        XCTAssertTrue(ownerPresenter.viewport.writtenWhole, "D14's writer drives Presenter.viewport")
        XCTAssertEqual(ownerPresenter.viewport.contentInset.bottom, 220, accuracy: 0.5)
        XCTAssertEqual(ownerPresenter.viewport.verticalScrollIndicatorInsets.bottom, 220, accuracy: 0.5)
        // Pinned reveal room on Presenter.viewport clears cleanly when fixing the document (`amount -> 0`).
        ownerPresenter.pinnedRoom.grow(ownerPresenter.viewport, by: 36)
        XCTAssertEqual(ownerPresenter.viewport.contentInset.bottom, 256, accuracy: 0.5)
        ownerPresenter.hostDocument(fixed: true)
        XCTAssertEqual(ownerPresenter.viewport.contentInset.bottom, 0, accuracy: 0.5, "fixing the document clears reveal room and releases the viewport")
        XCTAssertFalse(ownerPresenter.viewport.writtenWhole)
        XCTAssertTrue(ownerPresenter.viewport.automaticallyAdjustsScrollIndicatorInsets)

        // Route content viewport (`RouteController.fitContentViewport`): drives `contentViewport` via
        // D14's writer and supports `PinnedRoom.grow` with `documentNode != nil`.
        let scroll = try XCTUnwrap(ownerRoute.contentViewport)
        XCTAssertTrue(scroll.documentNode === ownerRoute.node)
        let win = try XCTUnwrap(ownerRouteView.window)
        let topInWindow = ownerRouteView.convert(CGPoint(x: 0, y: ownerRouteView.bounds.maxY - 240), to: win).y
        let editor = UITextField(frame: CGRect(x: 10, y: 10, width: 100, height: 30))
        ownerRouteView.addSubview(editor)
        defer { editor.removeFromSuperview() }
        XCTAssertTrue(editor.becomeFirstResponder())
        ownerPresenter.keyboardTop = topInWindow
        ownerRoute.fitContentViewport(in: ownerRouteView.bounds)
        XCTAssertTrue(scroll.writtenWhole, "D14's writer drives RouteController.contentViewport")
        XCTAssertEqual(scroll.contentInset.bottom, 240, accuracy: 1.0)
        XCTAssertEqual(scroll.verticalScrollIndicatorInsets.bottom, 240, accuracy: 1.0)
        ownerPresenter.pinnedRoom.grow(scroll, by: 40)
        XCTAssertEqual(scroll.contentInset.bottom, 280, accuracy: 1.0, "PinnedRoom expands route contentViewport through writer")
        XCTAssertEqual(scroll.implicitPortInsets.bottom, 240, accuracy: 1.0)
        ownerRoute.usesPageViewport = false
        ownerRoute.mount()
        XCTAssertFalse(scroll.writtenWhole, "unmounting contentViewport releases its writer claim")
        XCTAssertEqual(scroll.implicitRevealRoom, 0, accuracy: 0.5)
        editor.resignFirstResponder()

        // Under resizes-content with the keyboard up, an unclaimed implicit viewport keeps its live
        // `PinnedRoom` reveal room across repeated layout passes, and clears it once the keyboard ends.
        ownerPresenter.apply(wireBatch([["op": "props", "id": Int(ownerRoot.id), "set": ["interactiveWidget": "resizes-content"]]]))
        ownerPresenter.hostDocument(fixed: false)
        ownerPresenter.keyboardTop = topInWindow
        ownerPresenter.pinnedRoom.grow(ownerPresenter.viewport, by: 28)
        XCTAssertFalse(ownerPresenter.viewport.writtenWhole)
        ownerPresenter.setKeyboardInset(220)
        XCTAssertEqual(ownerPresenter.viewport.contentInset.bottom, 28, accuracy: 0.5,
                       "resizes-content layout pass must not wipe live unclaimed viewport reveal room")
        ownerPresenter.keyboardTop = nil
        ownerPresenter.setKeyboardInset(0)
        XCTAssertEqual(ownerPresenter.viewport.contentInset.bottom, 0, accuracy: 0.5,
                       "clearing keyboardTop unwinds unclaimed viewport reveal room")

        ownerRoute.usesPageViewport = true
        ownerRoute.mount()
        ownerRouteView.layoutIfNeeded()
        let contentScroll = try XCTUnwrap(ownerRoute.contentViewport)
        XCTAssertTrue(editor.becomeFirstResponder())
        ownerPresenter.keyboardTop = topInWindow
        ownerPresenter.pinnedRoom.grow(contentScroll, by: 32)
        ownerRoute.fitContentViewport(in: ownerRouteView.bounds)
        XCTAssertEqual(contentScroll.contentInset.bottom, 32, accuracy: 0.5,
                       "resizes-content fitContentViewport must not wipe live unclaimed reveal room")
        ownerPresenter.keyboardTop = nil
        ownerRoute.fitContentViewport(in: ownerRouteView.bounds)
        XCTAssertEqual(contentScroll.contentInset.bottom, 0, accuracy: 0.5,
                       "clearing keyboardTop unwinds unclaimed route contentViewport reveal room")
        editor.resignFirstResponder()
        ownerRoute.usesPageViewport = false
        ownerRoute.mount()

        // Under resizes-content with no route-owned editor, no `.keyboardInsets` safe-area contribution is written on
        // the route controller
        ownerPresenter.keyboardTop = topInWindow
        let keyContrib = ContributionsIOS.Identity(node: ownerRoute.node.id, operation: .keyboardInsets)
        SafeAreaSteps.stepping { ownerRoute.fitContentViewport(in: ownerRouteView.bounds) }
        XCTAssertEqual(ContributionsIOS.existing(on: ownerRoute)?.effect(of: keyContrib) ?? .zero, .zero,
                       "the route writes no search-key safe-area contribution")
        // Presenter.reset() releases any claimed session viewport.
        ownerPresenter.apply(wireBatch([["op": "props", "id": Int(ownerRoot.id), "set": ["interactiveWidget": "resizes-visual"]]]))
        ownerPresenter.hostDocument(fixed: false)
        ownerPresenter.setKeyboardInset(160)
        XCTAssertTrue(ownerPresenter.viewport.writtenWhole)
        ownerPresenter.reset()
        XCTAssertFalse(ownerPresenter.viewport.writtenWhole, "Presenter.reset releases the viewport claim")
        #if EXACT_INSPECT
        XCTAssertEqual(ScrollInsetsIOS.foreignWrites, [])
        #endif
    }

    func testATransparentBarLeavesTopUnclearedAndUninsetWhileKeepingBottomBand() throws {
        let session = try fixturePlan("EXACT_TRANSPARENT_BAR_PLAN", label: "owner-transparent-bar", beforeItsWindow: true)
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        let route = try XCTUnwrap(nav.topViewController as? RouteController)
        XCTAssertFalse(nav.isNavigationBarHidden, "the transparent bar still shows")
        let home = try node(session, "home-scroll"), sv = try XCTUnwrap(home.scroll)
        XCTAssertTrue(route.collapseScroll === home, "the bar follows the route's scroller")
        XCTAssertEqual(sv.adjustedContentInset.top, 0, accuracy: 0.5, "D14 cancels top adjustment for transparent bar")
        let hero = try node(session, "hero")
        XCTAssertEqual(hero.convert(hero.bounds, to: nil).minY, 0, accuracy: 0.5, "hero starts flush at the top edge under the bar")
        XCTAssertEqual(home.scrollOrigin, 0, accuracy: 0.5, "CSS scrollTop 0 is the top edge")
        XCTAssertEqual(session.presenter.owners.ownerCleared[route.node.id]?.top ?? -1, 0, accuracy: 0.5,
                       "ownerCleared reports 0 top clearance for transparent bar")
        let host = try XCTUnwrap(window?.rootViewController)
        host.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: 0, bottom: 44, right: 0)
        host.view.layoutIfNeeded()
        until("bottom band applies while top stays 0") { sv.adjustedContentInset.bottom >= 43.5 }
        XCTAssertEqual(sv.adjustedContentInset.top, 0, accuracy: 0.5, "top remains 0 when bottom band grows")

        // Pre-refresh pull-down on a transparent bar (`scrollOrigin == 0`) still triggers `isStretched`
        // and filters stretched top out of `band`, `margins`, and `chain[0]` without polluting resting top.
        let resting = try XCTUnwrap(session.presenter.owners.toldUpdates[route.node.id])
        let restingTop = try XCTUnwrap(resting.band?.top)
        sv.setContentOffset(CGPoint(x: 0, y: -60), animated: false)
        var stretchedUpdate = resting
        stretchedUpdate.band?.top = restingTop + 60
        if var m = stretchedUpdate.margins { m.root.top += 60; stretchedUpdate.margins = m }
        if !stretchedUpdate.chain.isEmpty, let t = stretchedUpdate.chain[0].target.insets?.top {
            stretchedUpdate.chain[0].target.insets?.top = t + 60
        }
        session.presenter.navigationHost.filterOwnerUpdate(&stretchedUpdate, for: route, view: route.surface, commit: true)
        XCTAssertEqual(stretchedUpdate.band?.top ?? -1, restingTop, accuracy: 0.5,
                       "transparent-bar pull filters stretched band before isRefreshing")
        XCTAssertEqual(stretchedUpdate.margins?.root.top ?? -1, resting.margins?.root.top ?? -2, accuracy: 0.5,
                       "pull stretch is also subtracted from root layout margins")
        XCTAssertEqual(stretchedUpdate.chain.first?.target.insets?.top ?? -1, resting.chain.first?.target.insets?.top ?? -2, accuracy: 0.5,
                       "pull stretch is also subtracted from owner chain target insets")
        // Speculative trial (`commit: false`) must not mutate live `restingIncomingTop` or `scrollOrigin`.
        let savedResting = route.restingIncomingTop?.top
        sv.setContentOffset(.zero, animated: false)
        var speculative = resting
        speculative.band?.top = restingTop + 99
        session.presenter.navigationHost.filterOwnerUpdate(&speculative, for: route, view: route.surface, commit: false)
        XCTAssertEqual(route.restingIncomingTop?.top, savedResting, "commit:false leaves live restingIncomingTop untouched")
    }

    func testLargeTitleScrollOriginAndPullToRefreshStretchFilter() throws {
        let session = try fixturePlan("EXACT_LARGE_TITLE_PLAN", label: "owner-large-title-refresh")
        let view = try XCTUnwrap(session.view)
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        let route = try XCTUnwrap(nav.topViewController as? RouteController)
        let feed = try node(session, "home-scroll"), scroll = try XCTUnwrap(feed.scroll)
        until("large title scrollOrigin settles") { route.collapseScroll === feed && feed.scrollOrigin > 20 }
        let restingOrigin = feed.scrollOrigin
        XCTAssertEqual(scroll.contentOffset.y + scroll.adjustedContentInset.top, 0, accuracy: 0.5, "opens at CSS scrollTop 0")
        XCTAssertEqual(restingOrigin, scroll.adjustedContentInset.top, accuracy: 0.5, "scrollOrigin matches resting top inset")

        // Pull-to-refresh stretching from the resting expanded title filters `OwnerUpdateIOS.band.top`
        // to the resting title height while preserving UIKit's refresh spinner room across resizes.
        let restingBandTop = try XCTUnwrap(session.presenter.owners.toldUpdates[route.node.id]?.band?.top)
        feed.handlers.insert("refresh")
        feed.props["refreshing"] = "true"
        feed.updateRefresh()
        let control = try XCTUnwrap(scroll.refreshControl)
        control.beginRefreshing()
        scroll.setContentOffset(CGPoint(x: 0, y: -scroll.adjustedContentInset.top - 60), animated: false)
        XCTAssertTrue(control.isRefreshing)
        let refreshInset = scroll.adjustedContentInset.top - scroll.safeAreaInsets.top

        for width: CGFloat in [600, 500, 450, 550] {
            view.frame.size = CGSize(width: width, height: 700)
            session.tellPage()
            window?.layoutIfNeeded()
            XCTAssertTrue(control.isRefreshing, "refresh stays active at width \(width)")
            XCTAssertEqual(scroll.adjustedContentInset.top - scroll.safeAreaInsets.top, refreshInset, accuracy: 0.5,
                           "refresh inset preserved at width \(width)")
            XCTAssertEqual(session.presenter.owners.toldUpdates[route.node.id]?.band?.top ?? -1, restingBandTop, accuracy: 0.5,
                           "pull-to-refresh stretch filtered from owner band at width \(width)")
            XCTAssertEqual(feed.scrollOrigin, restingOrigin, accuracy: 0.5,
                           "scrollOrigin held steady while refreshing at width \(width)")
        }

        control.endRefreshing()
        until("refresh ends cleanly") { !control.isRefreshing }
        view.frame.size = CGSize(width: 402, height: 874)
        session.tellPage()
        window?.layoutIfNeeded()

        // Authored scrollTop lands at the target and holds resting scrollOrigin across large-title collapse.
        feed.pendingScrollTop = 80
        feed.applyPendingScroll()
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        XCTAssertEqual(scroll.contentOffset.y + scroll.adjustedContentInset.top, 80, accuracy: 1.0)
        XCTAssertEqual(feed.scrollOrigin, restingOrigin, accuracy: 0.5, "scrollOrigin stays at expanded resting inset")
        feed.pendingScrollTop = 0
        feed.applyPendingScroll()
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        XCTAssertEqual(scroll.contentOffset.y + scroll.adjustedContentInset.top, 0, accuracy: 1.0)
    }

    func testDepartingAndOrphanedRouteHoldsOwnerSampleUntilGone() throws {
        let session = try fixturePlan("EXACT_NAVIGATION_BARS_PLAN", label: "owner-departing")
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        let host = try XCTUnwrap(window?.rootViewController)

        func pushTall() throws -> RouteController {
            let reply = Agent(session: session).tap(["id": Int(try node(session, "start-open-tall").id)])
            XCTAssertNil(reply["error"], "push tall route")
            until("tall pushed") { nav.viewControllers.count == 2 && nav.transitionCoordinator == nil }
            RunLoop.main.run(until: Date().addingTimeInterval(0.2))
            return try XCTUnwrap(nav.topViewController as? RouteController)
        }

        // Case A: departing route during animated pop retains its settled owner update until it leaves the window,
        // while the offscreen home route retains its `toldUpdates` entry (so `holdsOwnerSample` has a prior sample
        // if the returning route is unsettled or mid-bar-flip) and updates fresh once settled during the pop.
        let home = try XCTUnwrap(nav.topViewController as? RouteController)
        until("home has initial owner sample") { session.presenter.owners.toldUpdates[home.node.id] != nil }
        let homeBeforePush = try XCTUnwrap(session.presenter.owners.toldUpdates[home.node.id])
        let popped = try pushTall()
        XCTAssertEqual(session.presenter.owners.toldUpdates[home.node.id], homeBeforePush,
                       "offscreen route retains its toldUpdates entry instead of wiping it")
        host.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: 0, bottom: 0, right: 84)
        host.view.layoutIfNeeded()
        until("popped route clears side band") { (session.presenter.owners.toldUpdates[popped.node.id]?.band?.right ?? 0) >= 83.5 }
        let settledBand = try XCTUnwrap(session.presenter.owners.toldUpdates[popped.node.id]?.band)
        let content = try node(session, "tall-scroll")
        let contentWidth = content.bounds.width
        XCTAssertTrue(nav.popViewController(animated: true) === popped)
        let transition = try XCTUnwrap(nav.transitionCoordinator)
        XCTAssertTrue(transition.viewController(forKey: .from) === popped)
        XCTAssertNotNil(popped.view.window)
        // `home` (`start` in navigation-bars.contract) is barless (`barAbove == false`) while `tall` shows a bar.
        // Force a mid-transition bar-visibility mismatch (`isNavigationBarHidden == false` during the pop transition):
        // `holdsOwnerSample` must hold `home`'s preserved offscreen update rather than publishing the mismatched bar band.
        let wasBarHidden = nav.isNavigationBarHidden
        nav.setNavigationBarHidden(false, animated: false)
        XCTAssertFalse(nav.isNavigationBarHidden, "bar forced shown to mismatch barless destination route")
        XCTAssertTrue(session.presenter.navigationHost.holdsOwnerSample(for: home),
                      "bar-visibility mismatch during stack transition holds destination sample")
        session.presenter.owners.publish()
        XCTAssertEqual(session.presenter.owners.toldUpdates[home.node.id], homeBeforePush,
                       "mismatched bar during pop holds preserved offscreen update")
        nav.setNavigationBarHidden(wasBarHidden, animated: false)
        session.presenter.owners.publish()
        XCTAssertEqual(session.presenter.owners.toldUpdates[popped.node.id]?.band, settledBand,
                       "departing route holds its settled band while popping")
        XCTAssertEqual(content.bounds.width, contentWidth, accuracy: 0.5, "departing route does not reflow mid-pop")
        until("pop finishes") { nav.transitionCoordinator == nil && popped.view.window == nil }
        session.presenter.owners.publish()
        XCTAssertNil(session.presenter.owners.toldUpdates[popped.node.id], "departed route releases its owner sample")

        // Pop destination sampled fresh (not held at stale pre-pop band) after returning with side band active.
        until("pop destination updates to current side band") { (session.presenter.owners.toldUpdates[home.node.id]?.band?.right ?? 0) >= 83.5 }

        // Case B: cancelled swipe's briefly orphaned visible route keeps its block and owner sample until it leaves
        // the window.
        let orphaned = try pushTall()
        until("orphaned route clears side band") { (session.presenter.owners.toldUpdates[orphaned.node.id]?.band?.right ?? 0) >= 83.5 }
        let orphanedBand = try XCTUnwrap(session.presenter.owners.toldUpdates[orphaned.node.id]?.band)
        orphaned.willMove(toParent: nil)
        orphaned.removeFromParent()
        XCTAssertNil(orphaned.navigationController)
        XCTAssertNil(nav.transitionCoordinator)
        XCTAssertNotNil(orphaned.view.window)
        session.presenter.owners.publish()
        XCTAssertEqual(session.presenter.owners.toldUpdates[orphaned.node.id]?.band, orphanedBand,
                       "visible route temporarily out of its stack holds its owner sample")
        orphaned.view.removeFromSuperview()
        session.presenter.owners.publish()
        XCTAssertNil(session.presenter.owners.toldUpdates[orphaned.node.id],
                     "once removed from the window, the orphaned route releases its sample")
    }

    /// A take samples each shown route where its walk meets it and holds an offscreen route's last update: what it tells
    /// is what each route shows, and a take with nothing changed tells nothing.
    func testATakeTellsEachShownRoutesSampleAndAnOffscreenRoutesLastUpdate() throws {
        let session = try fixturePlan("EXACT_NAVIGATION_BARS_PLAN", label: "owner-take-walk")
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        let owners = session.presenter.owners, agent = Agent(session: session)
        let home = try XCTUnwrap(nav.topViewController as? RouteController)
        until("home has its owner sample") { owners.toldUpdates[home.node.id] != nil }
        let homeTold = try XCTUnwrap(owners.toldUpdates[home.node.id])
        XCTAssertNil(agent.tap(["id": Int(try node(session, "start-open-tall").id)])["error"], "push tall route")
        until("tall pushed") { nav.viewControllers.count == 2 && nav.transitionCoordinator == nil && !agent.nativeInFlight() }
        let tall = try XCTUnwrap(nav.topViewController as? RouteController)
        home.additionalSafeAreaInsets.top += 10
        tall.additionalSafeAreaInsets.top += 10
        tall.view.layoutIfNeeded()
        owners.publish()
        XCTAssertEqual(owners.toldUpdates[home.node.id], homeTold, "the offscreen route keeps its last update")
        XCTAssertEqual(owners.toldUpdates[tall.node.id], owners.sampleOwner(controller: tall, view: tall.surface),
                       "the shown route's update is its sample")
        let batches = session.appliedBatches
        owners.publish()
        XCTAssertEqual(session.appliedBatches, batches, "a take with nothing changed tells nothing")
    }

    func testDismissingModalHoldsOwnerSample() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "a sheet is presented from a window a scene holds") }
        let session = try fixturePlan("EXACT_NAVIGATION_BARS_PLAN", label: "owner-dismissing-modal")
        let openSheet = Agent(session: session).tap(["id": Int(try node(session, "start-open-sheet").id)])
        XCTAssertNil(openSheet["error"], "present modal sheet")
        until("modal sheet presented with owner sample") {
            guard let modalNav = session.presenter.modals.topNavigation,
                  let sheet = modalNav.topViewController as? RouteController else { return false }
            return session.presenter.owners.toldUpdates[sheet.node.id] != nil && modalNav.transitionCoordinator == nil
        }
        let modalNav = try XCTUnwrap(session.presenter.modals.topNavigation)
        let sheet = try XCTUnwrap(modalNav.topViewController as? RouteController)
        let sheetUpdate = try XCTUnwrap(session.presenter.owners.toldUpdates[sheet.node.id])
        modalNav.dismiss(animated: true)
        XCTAssertTrue(session.presenter.navigationHost.holdsOwnerSample(for: sheet),
                      "dismissing modal holds its owner sample")
        session.presenter.owners.publish()
        XCTAssertEqual(session.presenter.owners.toldUpdates[sheet.node.id], sheetUpdate,
                       "dismissing modal retains its settled owner sample during dismissal")
        until("modal dismissal finishes") { session.presenter.modals.topNavigation == nil }
    }

    private func node(_ session: ExactSession, _ testId: String) throws -> NodeView {
        try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == testId }, "no \(testId)")
    }

    private func fixturePlan(_ envVar: String, label: String, beforeItsWindow: Bool = false) throws -> ExactSession {
        let env = ProcessInfo.processInfo.environment
        let path = try XCTUnwrap(env[envVar], "build.mjs --test --ios compiles \(envVar)")
        let plan = try Data(contentsOf: URL(fileURLWithPath: path))
        let session = ExactApp.shared.makeSession(label: label)
        sessions.append(session)
        let view = ExactView(session: session)
        sessionView = view
        let host = UIViewController()
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        window.rootViewController = host
        self.window = window
        if beforeItsWindow {
            XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
            view.frame = window.bounds
            view.layoutIfNeeded()
        }
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        if !beforeItsWindow { XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error) }
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        waitForActivation(session)
        until("native layout ready") { !Agent(session: session).nativeInFlight() }
        return session
    }

    private func until(_ what: String, _ seconds: Double = 5, _ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(seconds)
        while !done(), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
        XCTAssertTrue(done(), what)
    }

    /// Repeated route layouts whose sampled owner state did not change skip full `OwnerBlocks.take`,
    /// while a real input change (such as `additionalSafeAreaInsets`) still publishes.
    func testUnchangedRouteLayoutSkipsRedundantOwnerTakeAndInputChangePublishes() throws {
        let session = try fixture()
        let (route, view) = try firstRoute(session)
        let owners = session.presenter.owners
        until("initial owner sample settled") {
            owners.told[route.node.id] != nil && owners.toldUpdates[route.node.id] != nil && !Agent(session: session).nativeInFlight()
        }
        view.setNeedsLayout()
        view.layoutIfNeeded()
        waitForMainQueue()
        waitForMainQueue()

        let before = owners.testTakeCount
        for _ in 0..<20 {
            view.setNeedsLayout()
            view.layoutIfNeeded()
        }
        waitForMainQueue()
        XCTAssertEqual(owners.testTakeCount, before, "unchanged route layouts must not trigger full OwnerBlocks.take")

        route.additionalSafeAreaInsets.top += 10
        view.setNeedsLayout()
        view.layoutIfNeeded()
        waitForMainQueue()
        XCTAssertGreaterThan(owners.testTakeCount, before, "changing an owner-sample input must publish")
    }

    /// Single-owner route publish shares `tell()`'s post-take `syncAfterTake()` tail on the
    /// unchanged fast path (keeping native views and `webNodes` synced without full takes) and
    /// falls back to full `publish()` when `ownerWritesDirty` is pending.
    func testSingleOwnerPublishSyncsEmbeddedSafeAreasAndOwnerWrites() throws {
        final class ObscureSpy: WebHosting {
            let inner = NoWebViews()
            var obscureCalls = 0
            var session: ExactSession? { get { inner.session } set { inner.session = newValue } }
            var status: String { inner.status }
            func create(owner: NodeView) -> ExactWebPlatformView? { nil }
            func update(_ owner: NodeView) {}
            func obscure(_ owner: NodeView, top: CGFloat, left: CGFloat, bottom: CGFloat, right: CGFloat, configuration: UInt64?) { obscureCalls += 1 }
            func reloadDocument(_ owner: NodeView) {}
            func destroy(id: UInt32) {}
            func hatched(_ id: UInt32) {}
            func hasFrame(_ target: String) -> Bool { false }
            func command(_ name: String, _ args: [Any]) {}
            func postMessage(_ target: String, _ text: String) {}
            func endSession() {}
            func snapshots() -> [UInt32: ExactWebImage] { [:] }
            func answered(_ reply: [String: Any], request: [String: Any]) -> Bool { false }
            func tree(_ line: String) -> [String: Any] { inner.tree(line) }
            func tap(_ owner: NodeView, request values: [String: Any], at: [Double]) -> [String: Any] { inner.tap(owner, request: values, at: at) }
            func type(_ owner: NodeView, request values: [String: Any]) -> [String: Any] { inner.type(owner, request: values) }
        }
        let spy = ObscureSpy()
        let prevMakeWeb = MediaLink.makeWeb
        MediaLink.makeWeb = { spy }
        defer { MediaLink.makeWeb = prevMakeWeb }

        let session = try fixture()
        let (route, view) = try firstRoute(session)
        let owners = session.presenter.owners
        until("initial owner sample settled") {
            owners.told[route.node.id] != nil && owners.toldUpdates[route.node.id] != nil && !Agent(session: session).nativeInFlight()
        }
        view.setNeedsLayout()
        view.layoutIfNeeded()
        waitForMainQueue()

        let baseline = owners.testTakeCount
        let webView = UIView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        view.addSubview(webView)
        route.node.web = webView
        defer {
            route.node.web = nil
            webView.removeFromSuperview()
        }
        XCTAssertTrue(session.presenter.webNodes.contains(route.node.id))
        let obscureBefore = spy.obscureCalls
        owners.publish(route: route)
        XCTAssertEqual(owners.testTakeCount, baseline, "active webNodes must keep single-owner fast path")
        XCTAssertEqual(spy.obscureCalls, obscureBefore + 1, "single-owner fast path must sync webNodes via syncAfterTake")

        let termsOp = wireBatch([[
            "op": "nativeTerms",
            "id": Int(route.node.id),
            "scrollTerms": [
                "reach": [0.0, 0.0, 0.0, 0.0],
                "reserved": [0.0, 0.0, 0.0, 0.0],
                "keyboard": [0.0, 0.0, 0.0, 0.0],
                "bandReaches": [false, false, false, false],
                "container": [false, false, false, false],
            ],
        ]]).ops[0]
        let clearTermsOp = wireBatch([["op": "nativeTerms", "id": Int(route.node.id)]]).ops[0]
        owners.applied(termsOp)
        defer { owners.applied(clearTermsOp) }
        XCTAssertTrue(owners.hasTouchedNativeTerms)
        owners.publish(route: route)
        XCTAssertEqual(owners.testTakeCount, baseline, "active nativeTerms must keep single-owner fast path")
        XCTAssertFalse(owners.hasTouchedNativeTerms, "single-owner fast path must still run syncEmbeddedSafeAreas")

        let writesOp = wireBatch([[
            "op": "ownerWrites",
            "id": Int(route.node.id),
            "additional": [0.0, 0.0, 0.0, 0.0],
            "padding": [0.0, 0.0, 0.0, 0.0],
        ]]).ops[0]
        owners.applied(writesOp)
        XCTAssertTrue(owners.ownerWritesDirty)
        owners.publish(route: route)
        XCTAssertEqual(owners.testTakeCount, baseline + 1, "dirty ownerWrites must fall back to full publish")
        XCTAssertFalse(owners.ownerWritesDirty, "fallback publish must clear ownerWritesDirty via syncOwnerWrites")
    }

    /// Non-spatial Core Animation keys on non-NodeView ancestors do not arm `NativeGeometry` on
    /// `FrameClock`, whereas in-flight spatial animations (`position`, `bounds`, `transform`) do.
    func testNonSpatialAncestorAnimationDoesNotArmNativeGeometryFrameClock() throws {
        let session = try fixture()
        let (_, view) = try firstRoute(session)
        let presenter = session.presenter
        until("initial owner sample settled") { !Agent(session: session).nativeInFlight() }
        let ancestor = try XCTUnwrap(view.superview?.layer)
        defer {
            ancestor.removeAllAnimations()
            presenter.nativeGeometry.changed()
        }

        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 1.0
        fade.toValue = 0.8
        fade.duration = 5.0
        ancestor.add(fade, forKey: "opacity")
        presenter.nativeGeometry.changed()
        waitForMainQueue()
        waitForMainQueue()
        waitForMainQueue()
        XCTAssertFalse(FrameClock.shared.wants(presenter.nativeGeometry),
                       "non-spatial ancestor animation must not arm NativeGeometry on FrameClock")
        ancestor.removeAnimation(forKey: "opacity")

        let slide = CABasicAnimation(keyPath: "position.y")
        slide.fromValue = ancestor.position.y
        slide.toValue = ancestor.position.y + 40
        slide.duration = 5.0
        ancestor.add(slide, forKey: "position.y")
        presenter.nativeGeometry.changed()
        until("in-flight spatial animation arms NativeGeometry on FrameClock") {
            FrameClock.shared.wants(presenter.nativeGeometry)
        }
    }

    /// `endViewChange()` publishes only when a `publish()` call was held while `viewChanges > 0`.
    func testEndViewChangePublishesOnlyWhenPublishWasHeld() throws {
        let session = try fixture()
        let (route, _) = try firstRoute(session)
        let owners = session.presenter.owners
        until("initial owner sample settled") {
            owners.told[route.node.id] != nil && !Agent(session: session).nativeInFlight()
        }

        let before = owners.testTakeCount
        owners.beginViewChange()
        owners.endViewChange()
        XCTAssertEqual(owners.testTakeCount, before, "endViewChange without a held publish must not run OwnerBlocks.take")

        owners.beginViewChange()
        owners.beginViewChange()
        owners.publish()
        XCTAssertEqual(owners.testTakeCount, before, "publish while viewChanges > 0 is held")
        owners.endViewChange()
        XCTAssertEqual(owners.testTakeCount, before, "inner endViewChange keeps publish held until outermost ends")
        owners.endViewChange()
        XCTAssertEqual(owners.testTakeCount, before + 1, "outermost endViewChange flushes a held publish once")
    }

    /// Ending editing when only `holdsEditor` changes (keyboard guide overlap stays 0) publishes
    /// `holdsEditor == false` synchronously in the current layout pass.
    func testEndEditingChangingOnlyHoldsEditorPublishesInCurrentLayoutPass() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "first responder tracking requires a hosted window scene") }
        let session = try fixture()
        let (route, routeView) = try firstRoute(session)
        let exactView = try XCTUnwrap(session.view)
        let owners = session.presenter.owners
        until("initial owner sample settled") {
            owners.told[route.node.id] != nil && owners.toldUpdates[route.node.id] != nil && !Agent(session: session).nativeInFlight()
        }

        let field = UITextField(frame: CGRect(x: 10, y: 10, width: 200, height: 34))
        field.inputView = UIView()
        routeView.addSubview(field)
        defer { field.removeFromSuperview() }

        XCTAssertTrue(field.becomeFirstResponder())
        XCTAssertTrue(session.presenter.ownsKeyboard(in: routeView), "route must own keyboard when field is first responder")
        exactView.layoutIfNeeded()
        XCTAssertEqual(owners.toldUpdates[route.node.id]?.holdsEditor, true,
                       "focusing an editor in the route must publish holdsEditor == true in the current layout pass")

        // Ensure snapshot is settled with holdsEditor == true and guide overlap == 0.
        exactView.layoutIfNeeded()

        // Resign first responder: textDidEndEditingNotification marks ExactView needing layout
        // in the current pass, and layoutIfNeeded() must publish holdsEditor == false synchronously
        // without deferring to the next main-queue turn.
        XCTAssertTrue(field.resignFirstResponder())
        exactView.layoutIfNeeded()
        XCTAssertEqual(owners.toldUpdates[route.node.id]?.holdsEditor, false,
                       "ending editing must publish holdsEditor == false in the current layout pass")
    }

    /// The native fixture booted in a window of the test host's scene, 402 by 874.
    func fixture(sends: Bool = true) throws -> ExactSession {
        let env = ProcessInfo.processInfo.environment
        let path = try XCTUnwrap(env["EXACT_FIXTURE_PLAN"], "build.mjs --test --ios compiles EXACT_FIXTURE_PLAN")
        let plan = try Data(contentsOf: URL(fileURLWithPath: path))
        let session = ExactApp.shared.makeSession(label: "owner-update")
        if !sends { session.presenter.owners.samplesOwners = false }
        sessions.append(session)
        let view = ExactView(session: session)
        sessionView = view
        let host = UIViewController()
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        // A scene's window fills its scene, as an app's does, so the keyboard's guides end where the screen does
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        let size = window.bounds.size
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        self.window = window
        XCTAssertNil(session.boot(plan: plan, size: size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        let deadline = Date().addingTimeInterval(5)
        while session.presenter.navigation.primaryOwner == nil, Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        return session
    }

    /// The first route shown in a window, as its controller and its view.
    func firstRoute(_ session: ExactSession) throws -> (any RouteSurface & UIViewController, UIView) {
        let routes = session.presenter.navigation.routeSurfaces.values
        let shown = routes.first { $0.surface.window != nil }
        let route = try XCTUnwrap(shown, "the fixture shows a route")
        return (route, route.surface)
    }
}
#endif
