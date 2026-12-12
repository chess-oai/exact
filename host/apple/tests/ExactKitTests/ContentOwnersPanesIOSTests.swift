#if os(iOS)
@testable import ExactKit
@testable import ExactNavigation
import UIKit
import XCTest

/// An arranged pane's safe area (LLP 1123 D11): the band nested containment withholds from it is
/// Exact's contribution on its holder's ledger, beside what the app adds there.
extension ContentOwnersIOSTests {
    func testAnAppsOwnInsetOnAnArrangedPaneStaysThroughItsSafeAreaPasses() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "arranged panes take their safe area in a window") }
        guard let (session, _, _, _, _, _) = try arrangedPeers(in: scene) else { throw missing("hinge", "the scene must show both panes side by side") }
        let p = session.presenter
        let holder = try XCTUnwrap(p.arrangements.entries.values.first?.holders.first)
        holder.additionalSafeAreaInsets.left += 6
        for _ in 0..<2 { p.arrangements.sync() }
        XCTAssertEqual(holder.additionalSafeAreaInsets.left, 6, accuracy: 0.5, "an app's own inset on a pane stays")
        holder.additionalSafeAreaInsets.left -= 6
    }

    /// A pane is an owner of its own (LLP 1123 D2, "Nested owners clear once"; D3): its content root clears the band
    /// UIKit gives its controller, not the route's, so a band on one pane moves only that pane's content, which its
    /// cross-passing vertical scroller clears in layout (`consumedBand`, D14).
    func testAnArrangedPanesContentClearsThePanesOwnBand() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "arranged panes take their safe area in a window") }
        guard let (session, root, _, _, _, _) = try arrangedPeers(in: scene) else { throw missing("hinge", "the scene must show both panes side by side") }
        let p = session.presenter, holders = try XCTUnwrap(p.arrangements.entries[root.id]).holders
        // How far each pane's box, its content root, ends before its holder's right edge, and its scroller's right clearance
        func clearance(_ holder: ArrangementPaneController) -> (box: CGFloat, port: CGFloat, inset: CGFloat) {
            let pane = holder.node, scroll = pane.scrollView
            let port = scroll.map { pane.scrollPortInsets($0).right } ?? -1
            return (holder.view.bounds.maxX - pane.convert(pane.laidOutBox, to: holder.view).maxX, port, scroll?.adjustedContentInset.right ?? -1)
        }
        func clears(_ holder: ArrangementPaneController) -> Bool {
            let (box, port, inset) = clearance(holder), band = holder.view.safeAreaInsets.right
            return abs(box - band) < 0.5 && abs(port - band) < 0.5 && abs(inset) < 0.5
        }
        let before = clearance(holders[1]).box - clearance(holders[0]).box
        holders[1].additionalSafeAreaInsets.right += 84
        until("each pane's content clears its own right band") {
            self.window?.layoutIfNeeded()
            return holders.allSatisfy(clears)
        }
        XCTAssertEqual(clearance(holders[1]).box - clearance(holders[0]).box - before, 84, accuracy: 0.5)
        holders[1].additionalSafeAreaInsets.right -= 84
    }

    /// Side by side, each pane meets its route's foot by its own rule (LLP 1123 D2, D3, D13): a pane that stops scrolling
    /// lays its content out above its band, while the other's scroller still reaches the foot, and it reaches the foot
    /// again once it scrolls.
    func testAPaneThatStopsScrollingKeepsAboveItsBandWhileTheOtherReachesTheFoot() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "arranged panes take their route's edges in a window") }
        guard let (session, _, first, second, route, _) = try arrangedPeers(in: scene) else { throw missing("hinge", "the scene must show both panes side by side") }
        let p = session.presenter
        let band = route.view.safeAreaInsets.bottom, foot = route.view.bounds.maxY
        XCTAssertGreaterThan(band, 0, "the route has a bar at its foot")
        func end(_ pane: NodeView) -> CGFloat {
            let view: UIView = pane.scrollView ?? pane
            return view.convert(view.bounds, to: route.view).maxY
        }
        func settle(_ what: String, _ done: @escaping () -> Bool) {
            until(what) { self.window?.layoutIfNeeded(); p.arrangements.sync(); return done() }
        }
        settle("both panes' scrollers reach the route's foot") { abs(end(first) - foot) < 1 && abs(end(second) - foot) < 1 }
        let scrolling = second.style
        second.applyStyle(scrolling.merging(["overflow_y": .string("hidden")]) { _, hidden in hidden })
        settle("the pane that stops scrolling ends above the band, the other at the foot") {
            abs(end(second) - (foot - band)) < 1 && abs(end(first) - foot) < 1
        }
        second.applyStyle(scrolling)
        settle("both reach the foot again: \(end(first)) and \(end(second)) of \(foot)") { abs(end(first) - foot) < 1 && abs(end(second) - foot) < 1 }
    }

    /// Shown panes reach their route's edges on the first split and through axis changes. Each
    /// clears its own band once, with no inset at a seam (LLP 1123 D2, "Nested owners clear once", D13, D14).
    func testArrangedPanesReachTheirRouteEdgesAndClearTheirOwnBands() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "pane owners take the safe areas of a hosted route") }
        let (session, route, panes) = try ownerPanes(in: scene)
        let p = session.presenter, box = try node(session, "panes")
        let routeNode = try XCTUnwrap(p.navigationHost.activeRoute?.node)
        let place = try XCTUnwrap(box.grid)
        let authoredLine = Array(box.authoredLine.map(\.id))
        let controller = UIArrangementViewController()
        controller.updateArrangement(.split, animated: false)
        XCTAssertTrue(p.arrangements.set(box.id, controller: controller))
        let entry = try XCTUnwrap(p.arrangements.entries[box.id])
        var twoPaneArrangements = 0

        func splitFits(_ first: CGRect, _ second: CGRect, horizontal: Bool) -> Bool {
            let (start, end) = horizontal ? (route.bounds.minX, route.bounds.maxX) : (route.bounds.minY, route.bounds.maxY)
            let (leading, seam, next, trailing) = horizontal
                ? (first.minX, first.maxX, second.minX, second.maxX)
                : (first.minY, first.maxY, second.minY, second.maxY)
            // Across the split each pane runs from one edge of the route to the other
            let across = [first, second].allSatisfy {
                horizontal ? sameEdge($0.minY, route.bounds.minY) && sameEdge($0.maxY, route.bounds.maxY)
                    : sameEdge($0.minX, route.bounds.minX) && sameEdge($0.maxX, route.bounds.maxX)
            }
            return across && sameEdge(leading, start) && sameEdge(seam, next) && sameEdge(trailing, end)
                && seam > start + 1 && next < end - 1
        }

        func checkPanes(_ arrangement: String, horizontal: Bool? = nil) {
            func shown() -> [(OwnerPane, ArrangementPaneController)] {
                zip(panes, entry.holders).compactMap { pane, holder in
                    entry.isHidden(holder) || holder.view.bounds.isEmpty ? nil : (pane, holder)
                }
            }
            func registers(_ holder: ArrangementPaneController, _ pane: OwnerPane) -> Bool {
                holder.contentScrollView(for: .top) === pane.scroll && holder.contentScrollView(for: .bottom) === pane.scroll
            }
            func allocation(_ holder: ArrangementPaneController) -> CGRect { holder.view.convert(holder.view.bounds, to: route) }
            func meetsAtSeam(_ visible: [(OwnerPane, ArrangementPaneController)]) -> Bool {
                // A pane shown alone has the whole route
                guard visible.count == 2 else {
                    return visible.count == 1 && edges(of: allocation(visible[0].1)).elementsEqual(edges(of: route.bounds), by: sameEdge)
                }
                let first = allocation(visible[0].1), second = allocation(visible[1].1)
                if let horizontal { return splitFits(first, second, horizontal: horizontal) }
                return splitFits(first, second, horizontal: true) || splitFits(first, second, horizontal: false)
            }
            until("\(arrangement) lays its panes out in the route's band") {
                self.window?.layoutIfNeeded()
                controller.view.layoutIfNeeded()
                let visible = shown()
                let frame = controller.view.convert(controller.view.bounds, to: route)
                return !visible.isEmpty
                    && self.edges(of: frame).elementsEqual(self.edges(of: route.bounds), by: self.sameEdge)
                    && meetsAtSeam(visible)
                    && visible.allSatisfy { pane, holder in
                        return p.owners.told[pane.node.id]?.block == .size(holder.view.bounds.size) && registers(holder, pane)
                            && self.paneFits(pane, allocation: allocation(holder), in: route)
                    }
            }
            let frame = controller.view.convert(controller.view.bounds, to: route)
            for (edge, expected) in zip(edges(of: frame), edges(of: route.bounds)) {
                XCTAssertEqual(edge, expected, accuracy: 1, arrangement)
            }
            XCTAssertEqual(box.grid?.layout, place.layout, "reach keeps the authored box in \(arrangement)")
            XCTAssertEqual(Array(box.authoredLine.map(\.id)), authoredLine, arrangement)
            XCTAssertEqual(routeNode.reach, .zero, arrangement)
            let visible = shown()
            XCTAssertFalse(visible.isEmpty, arrangement)
            if visible.count == 2 { twoPaneArrangements += 1 }
            XCTAssertTrue(meetsAtSeam(visible), "\(arrangement): two panes meet at an interior edge and span the route, and one shown alone has it whole")
            for (pane, holder) in visible {
                assertPane(pane, allocation: allocation(holder), in: route)
                XCTAssertTrue(registers(holder, pane), "\(arrangement): a pane's edges follow the scroller it registers")
            }
        }

        checkPanes("the initial split")
        controller.updateArrangement(.split.axes(.horizontal), animated: false)
        checkPanes("the horizontal split", horizontal: true)
        controller.updateArrangement(.split.axes(.vertical), animated: false)
        checkPanes("the vertical split", horizontal: false)

        XCTAssertTrue(p.arrangements.set(box.id, controller: nil))
        until("retiring the arrangement returns the box and the CSS scrollers to their route") {
            self.window?.layoutIfNeeded()
            return box.reach == .zero && box.grid?.drawn == place.drawn && panes.allSatisfy {
                p.owners.told[$0.node.id] == nil && $0.node.superview === box.container
                    && self.paneFits($0, allocation: self.cssAllocation($0, in: route), in: route)
            }
        }
        XCTAssertEqual(box.grid?.layout, place.layout)
        XCTAssertEqual(box.reach, .zero)
        XCTAssertEqual(box.grid?.drawn, place.drawn)
        for pane in panes { assertPane(pane, allocation: cssAllocation(pane, in: route), in: route) }
        if twoPaneArrangements == 0 { throw XCTSkip("This scene shows one pane at a time.") }
    }

    /// With nothing written about sides, an arrangement on the open display runs under the side band to the display's
    /// edge, so its panes meet at the fold. Only the pane under the band clears it, in its own content, and its
    /// indicator stays at the display's edge (LLP 1123 D3, D13, D14).
    func testArrangedPanesMeetAtTheFoldAndClearTheirOwnSideBand() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "pane owners take the safe areas of a hosted route") }
        let (session, route, panes) = try ownerPanes(in: scene)
        let bounds = route.bounds, band = route.safeAreaInsets
        let divisions = ReservedRegions.divisions(of: route) ?? []
        guard divisions.count == 1, let fold = divisions.first?.frame, !fold.isEmpty,
              fold.minY <= bounds.minY, fold.maxY >= bounds.maxY,
              fold.minX > bounds.minX, fold.maxX < bounds.maxX, band.left > 0 || band.right > 0 else {
            throw missing("hinge", "the route must lie across an upright fold with a band on one side, as on an iPhone Duo opened flat and not turned")
        }

        let p = session.presenter, box = try node(session, "panes")
        let controller = UIArrangementViewController()
        controller.updateArrangement(.split, animated: false)
        XCTAssertTrue(p.arrangements.set(box.id, controller: controller))
        let entry = try XCTUnwrap(p.arrangements.entries[box.id])
        typealias Shown = (pane: OwnerPane, holder: ArrangementPaneController, allocation: CGRect)
        // The panes UIKit shows, from the route's left
        func shown() -> [Shown] {
            var out: [Shown] = []
            for (pane, holder) in zip(panes, entry.holders) where !entry.isHidden(holder) && !holder.view.bounds.isEmpty {
                out.append((pane, holder, holder.view.convert(holder.view.bounds, to: route)))
            }
            return out.sorted { $0.allocation.minX < $1.allocation.minX }
        }
        // The route's band on each side an allocation lies under
        func sides(_ allocation: CGRect) -> (left: CGFloat, right: CGFloat) {
            (sameEdge(allocation.minX, bounds.minX) ? band.left : 0, sameEdge(allocation.maxX, bounds.maxX) ? band.right : 0)
        }
        until("both panes lie across the route, meet at the fold and clear their own bands") {
            self.window?.layoutIfNeeded()
            controller.view.layoutIfNeeded()
            let frame = controller.view.convert(controller.view.bounds, to: route), across = shown()
            return across.count == 2 && self.edges(of: frame).elementsEqual(self.edges(of: bounds), by: self.sameEdge)
                && self.sameEdge(across[0].allocation.minX, bounds.minX) && self.sameEdge(across[1].allocation.maxX, bounds.maxX)
                && self.sameEdge(across[0].allocation.maxX, across[1].allocation.minX) && self.sameEdge(across[0].allocation.maxX, fold.midX)
                && across.allSatisfy { one in
                    let safe = one.holder.view.safeAreaInsets, own = sides(one.allocation)
                    return self.sameEdge(safe.left, own.left) && self.sameEdge(safe.right, own.right)
                        && self.paneFits(one.pane, allocation: one.allocation, in: route)
                }
        }

        let frame = controller.view.convert(controller.view.bounds, to: route), across = shown()
        for (edge, values) in zip(["top", "right", "bottom", "left"], zip(edges(of: frame), edges(of: bounds))) {
            XCTAssertEqual(values.0, values.1, accuracy: 1, "the arrangement reaches the route's \(edge) edge")
        }
        guard across.count == 2 else { return XCTFail("UIKit shows \(across.count) of the two panes") }
        XCTAssertEqual(across[0].allocation.minX, bounds.minX, accuracy: 1, "the left pane starts at the route's left edge")
        XCTAssertEqual(across[0].allocation.maxX, across[1].allocation.minX, accuracy: 1, "the panes meet")
        XCTAssertEqual(across[0].allocation.maxX, fold.midX, accuracy: 1, "they meet at the middle of the fold")
        XCTAssertEqual(across[1].allocation.maxX, bounds.maxX, accuracy: 1, "the right pane ends at the route's right edge")
        for (pane, holder, allocation) in across {
            let safe = holder.view.safeAreaInsets, own = sides(allocation), name = pane.node.props["testId"] ?? "pane"
            XCTAssertEqual(safe.left, own.left, accuracy: 1, "UIKit gives \(name) the left band only where it lies under it")
            XCTAssertEqual(safe.right, own.right, accuracy: 1, "UIKit gives \(name) the right band only where it lies under it")
            assertPane(pane, allocation: allocation, in: route)
            // The vertical indicator as UIKit draws it, whole under every view that clips above it
            pane.scroll.flashScrollIndicators()
            window?.layoutIfNeeded()
            let bar = try XCTUnwrap(pane.scroll.subviews.first {
                String(describing: type(of: $0)) == "_UIScrollViewScrollIndicator" && $0.bounds.height > $0.bounds.width
            }, "\(pane.scroll.subviews)")
            let drawn = bar.convert(bar.bounds, to: route)
            var clip = bounds, above = bar.superview
            while let view = above, view !== route {
                if view.clipsToBounds { clip = clip.intersection(view.convert(view.bounds, to: route)) }
                above = view.superview
            }
            XCTAssertTrue(clip.contains(drawn), "\(name) indicator \(drawn) shows whole in \(clip)")
            if own.right > 0 {
                XCTAssertGreaterThanOrEqual(drawn.minX, allocation.maxX - own.right, "\(name) indicator lies in the band, past its content")
            }
        }
    }

    /// In a row holding a column ending in a button beside an arrangement, the sibling button stays above the route's
    /// bottom safe-area band while the arrangement's panes still reach the route's foot and clear their own bottom band.
    func testAnArrangementBesideASiblingInARowLeavesTheSiblingAboveTheBottomBar() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "arranged panes take their safe area in a window") }
        let session = try fixture("owner-panes-row", scene.coordinateSpace.bounds.size, plan: "EXACT_OWNER_PANES_PLAN")
        let p = session.presenter
        XCTAssertTrue(session.navigate("/row"))
        until("row route is active") {
            guard let active = p.navigationHost.activeRoute,
                  let panes = p.views.values.first(where: { $0.props["testId"] == "row-panes" }) else { return false }
            return panes.isDescendant(of: active.view) && !p.navigationHost.holdsAgentTargets
        }
        let routeController = try XCTUnwrap(p.navigationHost.activeRoute)
        routeController.additionalSafeAreaInsets.bottom = 49
        let route = try XCTUnwrap(routeController.view)
        let box = try node(session, "row-panes")
        let button = try node(session, "rail-bottom")
        let panes: [OwnerPane] = try ["first", "second"].map { name in
            let pane = try node(session, "row-pane-\(name)")
            return (pane, try XCTUnwrap(pane.scrollView), try node(session, "row-\(name)-top"))
        }
        let controller = UIArrangementViewController()
        controller.updateArrangement(.split, animated: false)
        XCTAssertTrue(p.arrangements.set(box.id, controller: controller))
        let entry = try XCTUnwrap(p.arrangements.entries[box.id])
        func summary() -> String {
            let band = route.safeAreaInsets.bottom
            let arranged = controller.view.convert(controller.view.bounds, to: route)
            let buttonRect = button.convert(button.bounds, to: route)
            let ports = panes.map { $0.node.scrollPortInsets($0.scroll).bottom }
            return "band=\(band) route=\(route.bounds) boxReach=\(box.reach) arranged=\(arranged) button=\(buttonRect) ports=\(ports)"
        }
        until("row arrangement lays out beside its sibling button") {
            self.window?.layoutIfNeeded()
            controller.view.layoutIfNeeded()
            let band = route.safeAreaInsets.bottom
            let shown = zip(panes, entry.holders).filter { !entry.isHidden($0.1) && !$0.1.view.bounds.isEmpty }
            let arranged = controller.view.convert(controller.view.bounds, to: route)
            let buttonBottom = button.convert(button.bounds, to: route).maxY
            return band >= 49 && !shown.isEmpty
                && buttonBottom <= route.bounds.maxY - band + 1
                && self.sameEdge(arranged.maxY, route.bounds.maxY)
                && shown.allSatisfy { pane, holder in
                    let allocation = holder.view.convert(holder.view.bounds, to: route)
                    let expectedBottom = self.sameEdge(allocation.maxY, route.bounds.maxY) ? band : 0
                    return p.owners.told[pane.node.id]?.block == .size(holder.view.bounds.size)
                        && self.sameEdge(pane.node.scrollPortInsets(pane.scroll).bottom, expectedBottom)
                }
        }
        let info = summary()
        let band = route.safeAreaInsets.bottom
        let buttonBottom = button.convert(button.bounds, to: route).maxY
        XCTAssertLessThanOrEqual(buttonBottom, route.bounds.maxY - band + 1,
                                 "sibling button in the row must stay above the bottom bar (\(info))")
        let arranged = controller.view.convert(controller.view.bounds, to: route)
        XCTAssertEqual(arranged.maxY, route.bounds.maxY, accuracy: 1, "arrangement reaches the route's bottom edge (\(info))")
        XCTAssertGreaterThan(arranged.minX, button.convert(button.bounds, to: route).maxX - 1, "arrangement sits beside the rail (\(info))")
        let bottomPanes = zip(panes, entry.holders).filter { !entry.isHidden($0.1) && !$0.1.view.bounds.isEmpty && sameEdge($0.1.view.convert($0.1.view.bounds, to: route).maxY, route.bounds.maxY) }
        XCTAssertFalse(bottomPanes.isEmpty, "at least one arranged pane reaches the route's bottom edge (\(info))")
        for (pane, _) in bottomPanes {
            XCTAssertEqual(pane.node.scrollPortInsets(pane.scroll).bottom, band, accuracy: 1, "bottom pane clears its own bottom band (\(info))")
        }
        routeController.additionalSafeAreaInsets.bottom = 0
    }

    /// Both side-by-side scrollers reach their route's top and bottom and inset their own content
    /// by the band's depth (LLP 1123 D13, D14).
    func testSideBySideScrollersReachTheirRouteEdges() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "side-by-side scrollers take the safe area of a hosted route") }
        let (_, route, panes) = try ownerPanes(in: scene)
        XCTAssertEqual(panes[0].node.convert(panes[0].node.bounds, to: route).maxX,
                       panes[1].node.convert(panes[1].node.bounds, to: route).minX, accuracy: 1)
        for pane in panes { assertPane(pane, allocation: cssAllocation(pane, in: route), in: route) }
    }

    private typealias OwnerPane = (node: NodeView, scroll: UIScrollView, firstRow: NodeView)

    private func ownerPanes(in scene: UIWindowScene) throws -> (ExactSession, UIView, [OwnerPane]) {
        let session = try fixture("owner-panes", scene.coordinateSpace.bounds.size, plan: "EXACT_OWNER_PANES_PLAN")
        let route = try XCTUnwrap(session.presenter.navigationHost.activeRoute?.view)
        let panes: [OwnerPane] = try ["first", "second"].map { name in
            let pane = try node(session, "pane-\(name)")
            return (pane, try XCTUnwrap(pane.scrollView), try node(session, "\(name)-top"))
        }
        until("both CSS scrollers reach the route's band") {
            self.window?.layoutIfNeeded()
            return route.safeAreaInsets.top > 0 && panes.allSatisfy {
                self.paneFits($0, allocation: self.cssAllocation($0, in: route), in: route)
            }
        }
        return (session, route, panes)
    }

    private func cssAllocation(_ pane: OwnerPane, in route: UIView) -> CGRect {
        let box = pane.node.convert(pane.node.bounds, to: route), band = route.safeAreaInsets
        let left = sameEdge(box.minX, route.bounds.minX + band.left) ? route.bounds.minX : box.minX
        let right = sameEdge(box.maxX, route.bounds.maxX - band.right) ? route.bounds.maxX : box.maxX
        return CGRect(x: left, y: route.bounds.minY, width: right - left, height: route.bounds.height)
    }

    private func edges(of rect: CGRect) -> [CGFloat] { [rect.minY, rect.maxX, rect.maxY, rect.minX] }

    private func sameEdge(_ lhs: CGFloat, _ rhs: CGFloat) -> Bool { abs(lhs - rhs) < 1 }

    private func paneGeometry(_ pane: OwnerPane, allocation: CGRect, in route: UIView)
        -> (frame: [CGFloat], port: [CGFloat], expected: [CGFloat], row: CGRect, content: CGRect, crossAxisX: Bool) {
        let frame = pane.scroll.convert(pane.scroll.bounds, to: route)
        let port = pane.node.scrollPortInsets(pane.scroll), band = route.safeAreaInsets
        let expected = zip(zip(edges(of: allocation), edges(of: route.bounds)), [band.top, band.right, band.bottom, band.left]).map {
            sameEdge($0.0, $0.1) ? $1 : 0
        }
        let row = pane.firstRow.convert(pane.firstRow.bounds, to: route)
        let crossAxisX = (pane.scroll as? ScrollView)?.crossAxisX == true
        return (edges(of: frame), [port.top, port.right, port.bottom, port.left], expected, row, frame.inset(by: port), crossAxisX)
    }

    private func paneFits(_ pane: OwnerPane, allocation: CGRect, in route: UIView) -> Bool {
        let g = paneGeometry(pane, allocation: allocation, in: route)
        let inset = pane.scroll.adjustedContentInset
        let expectedWidth = g.crossAxisX ? pane.scroll.bounds.width : g.content.width
        let horizontalInsetsZero = !g.crossAxisX || (abs(inset.left) < 0.5 && abs(inset.right) < 0.5)
        return pane.scroll.writerHolds && pane.scroll.contentInsetAdjustmentBehavior == .automatic
            && g.frame.elementsEqual(edges(of: allocation), by: sameEdge)
            && g.port.elementsEqual(g.expected, by: sameEdge) && horizontalInsetsZero
            && sameEdge(g.row.minY, allocation.minY + g.expected[0])
            && sameEdge(pane.scroll.contentSize.width, expectedWidth)
            && sameEdge(g.row.minX, g.content.minX) && sameEdge(g.row.maxX, g.content.maxX)
    }

    private func assertPane(_ pane: OwnerPane, allocation: CGRect, in route: UIView, file: StaticString = #filePath, line: UInt = #line) {
        let g = paneGeometry(pane, allocation: allocation, in: route), name = pane.node.props["testId"] ?? "pane"
        let owner = ViewPresentation.controller(for: pane.node, layout: true)
        let inset = pane.scroll.adjustedContentInset
        XCTAssertTrue(pane.scroll.writerHolds, name, file: file, line: line)
        XCTAssertEqual(pane.scroll.contentInsetAdjustmentBehavior, .automatic, name, file: file, line: line)
        XCTAssertTrue(g.crossAxisX, "\(name) clears side bands in layout", file: file, line: line)
        XCTAssertEqual(inset.left, 0, accuracy: 0.5, "\(name) left content inset stays zero", file: file, line: line)
        XCTAssertEqual(inset.right, 0, accuracy: 0.5, "\(name) right content inset stays zero", file: file, line: line)
        for (i, edge) in ["top", "right", "bottom", "left"].enumerated() {
            XCTAssertEqual(g.frame[i], edges(of: allocation)[i], accuracy: 1, "\(name) \(edge) frame", file: file, line: line)
            XCTAssertEqual(g.port[i], g.expected[i], accuracy: 1,
                           "\(name) \(edge) clearance, owner band \(String(describing: owner?.view.safeAreaInsets)), scroll band \(pane.scroll.safeAreaInsets)",
                           file: file, line: line)
        }
        XCTAssertEqual(g.row.minY, allocation.minY + g.expected[0], accuracy: 1, "\(name) first row", file: file, line: line)
        XCTAssertEqual(pane.scroll.contentSize.width, pane.scroll.bounds.width, accuracy: 1, "\(name) content width", file: file, line: line)
        XCTAssertLessThanOrEqual(pane.scroll.contentSize.width + inset.left + inset.right, pane.scroll.bounds.width + 0.5,
                                 "\(name) no sideways range", file: file, line: line)
        XCTAssertEqual(g.row.minX, g.content.minX, accuracy: 1, "\(name) first row starts past the left band", file: file, line: line)
        XCTAssertEqual(g.row.maxX, g.content.maxX, accuracy: 1, "\(name) first row ends at the right band", file: file, line: line)
        XCTAssertTrue(pane.scroll.automaticallyAdjustsScrollIndicatorInsets, "UIKit places \(name)'s indicators", file: file, line: line)
        let indicator = pane.scroll.verticalScrollIndicatorInsets
        XCTAssertEqual(indicator.left, 0, accuracy: 0.5, "\(name) indicator left inset", file: file, line: line)
        XCTAssertEqual(indicator.right, 0, accuracy: 0.5, "\(name) indicator right inset", file: file, line: line)
    }
}
#endif
