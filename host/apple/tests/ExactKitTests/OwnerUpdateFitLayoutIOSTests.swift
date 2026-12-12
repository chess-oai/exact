#if os(iOS)
@testable import ExactKit
@testable import ExactNavigation
import UIKit
import XCTest

extension OwnerUpdateIOSTests {
    /// Invalidating a descendant bar or route view without invalidating `primaryOwner.view` still
    /// lays out the dirty descendant and publishes the updated owner band on `ExactView.fit()`.
    func testDescendantBarAndRouteInvalidationLaysOutAndPublishesOnFit() throws {
        let session = try fixture()
        let (route, routeView) = try firstRoute(session)
        let rc = try XCTUnwrap(route as? RouteController)
        let nav = try XCTUnwrap(route.navigationController)
        let primaryOwner = try XCTUnwrap(session.presenter.navigation.primaryOwner)
        let exactView = try XCTUnwrap(session.view)
        let owners = session.presenter.owners
        waitFor("initial owner sample settled") {
            owners.told[route.node.id] != nil && owners.toldUpdates[route.node.id] != nil && !Agent(session: session).nativeInFlight()
        }
        exactView.fit()

        // Navigation bar invalidation leaves primaryOwner.view.layer.needsLayout() false.
        nav.navigationBar.setNeedsLayout()
        XCTAssertTrue(nav.navigationBar.layer.needsLayout())
        XCTAssertFalse(primaryOwner.view.layer.needsLayout(),
                       "CALayer.needsLayout does not propagate from navigationBar to primaryOwner")
        exactView.fit()
        XCTAssertFalse(nav.navigationBar.layer.needsLayout(),
                       "ExactView.fit() must lay out a dirty descendant navigation bar")

        // Route safe-area change + invalidation marks routeView dirty without marking primaryOwner.view
        // dirty; ExactView.fit() must lay out routeView and publish the updated top band.
        let bandTopBefore = try XCTUnwrap(owners.toldUpdates[route.node.id]?.band?.top)
        let addedTop: CGFloat = 14
        rc.additionalSafeAreaInsets.top += addedTop
        defer { rc.additionalSafeAreaInsets.top -= addedTop }
        rc.viewSafeAreaInsetsDidChange()
        XCTAssertTrue(routeView.layer.needsLayout())
        XCTAssertFalse(primaryOwner.view.layer.needsLayout(),
                       "CALayer.needsLayout does not propagate from routeView to primaryOwner")
        XCTAssertTrue(session.presenter.navigation.holdsOwnerSample(for: route))
        exactView.fit()
        XCTAssertFalse(routeView.layer.needsLayout(),
                       "ExactView.fit() must lay out a dirty descendant route view")
        XCTAssertFalse(session.presenter.navigation.holdsOwnerSample(for: route),
                       "laying out the dirty route view must settle safeAreaNeedsLayout")
        let bandTopAfter = try XCTUnwrap(owners.toldUpdates[route.node.id]?.band?.top)
        XCTAssertEqual(bandTopAfter, bandTopBefore + addedTop, accuracy: 0.5,
                       "ExactView.fit() must publish the updated route top band in toldUpdates")
    }

    /// Changing a route-owned scroller's `scrollFacts` or primary container bar configuration with
    /// unchanged `ExactView` bounds and route block publishes the new `OwnerUpdateIOS` on `fit()`.
    func testRouteScrollFactsAndBarConfigChangeWithUnchangedBoundsPublishOnFit() throws {
        let session = try fixture()
        let (route, routeView) = try firstRoute(session)
        let nav = try XCTUnwrap(route.navigationController)
        let exactView = try XCTUnwrap(session.view)
        let owners = session.presenter.owners
        waitFor("initial owner sample settled") {
            owners.told[route.node.id] != nil && owners.toldUpdates[route.node.id] != nil && !Agent(session: session).nativeInFlight()
        }

        // Mount a route-owned scroll view on the route node so its scrollFacts live in
        // OwnerUpdateIOS (excluded from SessionUpdateWire.scrollFacts).
        let scrollNode = route.node
        session.presenter.apply(wireBatch([
            ["op": "style", "id": Int(scrollNode.id), "style": ["overflow_y": "scroll"]],
            ["op": "content", "id": Int(scrollNode.id), "w": 390.0, "h": 2000.0],
        ]))
        let scrollView = try XCTUnwrap(scrollNode.scrollView, "overflow_y: scroll creates a route-owned scroll view")
        exactView.fit()
        let initialFact = try XCTUnwrap(
            owners.toldUpdates[route.node.id]?.scrollFacts.first(where: { $0.view == scrollNode.id }),
            "route scroll view must be reported in OwnerUpdateIOS.scrollFacts"
        )

        let boundsBefore = exactView.bounds
        let routeBoundsBefore = routeView.bounds
        let sessionBefore = owners.toldSession
        let targetLeftInset: CGFloat = 28
        scrollView.contentInset.left = targetLeftInset
        XCTAssertEqual(exactView.bounds, boundsBefore)
        XCTAssertEqual(routeView.bounds, routeBoundsBefore)
        XCTAssertEqual(session.presenter.sessionUpdate(of: exactView), sessionBefore,
                       "route-owned scrollFacts change must not alter SessionUpdateWire")

        exactView.fit()
        let updatedFact = try XCTUnwrap(
            owners.toldUpdates[route.node.id]?.scrollFacts.first(where: { $0.view == scrollNode.id })
        )
        XCTAssertEqual(updatedFact.geometry.adjustedContentInset.left,
                       initialFact.geometry.adjustedContentInset.left + targetLeftInset,
                       accuracy: 0.5,
                       "updated route scrollFacts must be published in toldUpdates")

        // Changing primary nav bar configuration without changing bounds/block also updates toldUpdates.
        let configBefore = owners.toldUpdates[route.node.id]?.configuration
        let largeBefore = nav.navigationBar.prefersLargeTitles
        nav.navigationBar.prefersLargeTitles = !largeBefore
        defer { nav.navigationBar.prefersLargeTitles = largeBefore }
        exactView.fit()
        XCTAssertNotEqual(owners.toldUpdates[route.node.id]?.configuration, configBefore,
                          "updated bar configuration must be published in toldUpdates")
    }

    /// A keyboard-only `fit(layoutOwner: false)` leaves a dirty primary owner and descendant
    /// unlaid, and a subsequent `fit(layoutOwner: true)` lays both out and publishes the updated band.
    func testAKeyboardOnlyFitLeavesADirtyOwnerToTheNextFitThatLaysItOutAndPublishes() throws {
        let session = try fixture()
        let (route, _) = try firstRoute(session)
        let rc = try XCTUnwrap(route as? RouteController)
        let nav = try XCTUnwrap(route.navigationController)
        let primaryOwner = try XCTUnwrap(session.presenter.navigation.primaryOwner)
        let exactView = try XCTUnwrap(session.view)
        let owners = session.presenter.owners
        waitFor("initial owner sample settled") {
            owners.told[route.node.id] != nil && owners.toldUpdates[route.node.id] != nil && !Agent(session: session).nativeInFlight()
        }
        exactView.fit(layoutOwner: true)
        let bandTopBefore = try XCTUnwrap(owners.toldUpdates[route.node.id]?.band?.top)

        let addedTop: CGFloat = 10
        rc.additionalSafeAreaInsets.top += addedTop
        defer { rc.additionalSafeAreaInsets.top -= addedTop }
        primaryOwner.view.setNeedsLayout()
        nav.navigationBar.setNeedsLayout()
        XCTAssertTrue(primaryOwner.view.layer.needsLayout())
        XCTAssertTrue(nav.navigationBar.layer.needsLayout())

        exactView.fit(layoutOwner: false)
        XCTAssertTrue(primaryOwner.view.layer.needsLayout(),
                      "layoutOwner:false fit must leave primaryOwner layout pending")
        XCTAssertTrue(nav.navigationBar.layer.needsLayout(),
                      "layoutOwner:false fit must leave descendant layout pending")

        exactView.fit(layoutOwner: true)
        XCTAssertFalse(primaryOwner.view.layer.needsLayout(),
                       "subsequent layoutOwner:true fit must lay out primaryOwner")
        XCTAssertFalse(nav.navigationBar.layer.needsLayout(),
                       "subsequent layoutOwner:true fit must lay out dirty descendants")
        XCTAssertEqual(try XCTUnwrap(owners.toldUpdates[route.node.id]?.band?.top), bandTopBefore + addedTop, accuracy: 0.5,
                       "subsequent layoutOwner:true fit must publish the updated owner band")
    }
}
#endif
