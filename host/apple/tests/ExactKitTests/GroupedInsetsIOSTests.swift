#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactGroupedLists

/// LLP 1123 D15: the regions a grouped list's insets are measured from, its rows' content
/// margins and background insets, and where its indicators lie.
final class GroupedInsetsIOSTests: GroupedListFixture {
    func testTheListsInsetsReferencesSetItsLayoutAndSections() throws {
        let p = presenter { self.model() }
        defer { window.isHidden = true }
        let collection = try list(p).collection
        let layout = try XCTUnwrap(collection.collectionViewLayout as? UICollectionViewCompositionalLayout)
        // Margins wide enough to tell measuring from them from measuring from the list's edge
        collection.preservesSuperviewLayoutMargins = false
        collection.insetsLayoutMarginsFromSafeArea = false
        collection.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 0, leading: 60, bottom: 0, trailing: 60)
        let card = { (rows: [String: Any]) throws -> CGFloat in
            p.apply(wireBatch([["op": "style", "id": 1, "style": rows.merging(["overflow_y": "scroll"]) { a, _ in a }]]))
            return try self.cell(p, 10).frame.minX
        }
        let margins = try card(["list_section_insets_reference": "layout-margins"])
        let edge = try card(["list_section_insets_reference": "none"])
        XCTAssertGreaterThanOrEqual(margins, 60, "the card is inset from the list's margins")
        XCTAssertLessThan(edge, margins, "the card is inset from the list's edge")
        // The layout's own region follows its row, and UIKit's choice comes back as it goes
        _ = try card(["list_insets_reference": "none"])
        XCTAssertEqual(layout.configuration.contentInsetsReference, .none)
        _ = try card([:])
        XCTAssertEqual(layout.configuration.contentInsetsReference, GroupedCollectionView.defaultLayoutInsetsReference)
    }

    /// LLP 1123 D15: a grouped list that names no `list_insets_reference` keeps UIKit's default
    /// `UICollectionViewCompositionalLayoutConfiguration().contentInsetsReference` (`.safeArea`),
    /// matching a hand-built inset-grouped `UICollectionView` on initial mount and after clearing an override.
    func testUnnamedGroupedListMatchesHandBuiltDefaultContentInsetsReference() throws {
        let p = presenter(inController: true) { self.model() }
        defer { window.isHidden = true }
        let root = try XCTUnwrap(window.rootViewController)
        root.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: 24, bottom: 0, right: 24)
        let exact = try list(p).collection
        let exactLayout = try XCTUnwrap(exact.collectionViewLayout as? UICollectionViewCompositionalLayout)

        let defaultRef = UICollectionViewCompositionalLayoutConfiguration().contentInsetsReference
        XCTAssertEqual(defaultRef, .safeArea, "UIKit's compositional layout configuration defaults to .safeArea")
        XCTAssertEqual(GroupedCollectionView.defaultLayoutInsetsReference, defaultRef)
        XCTAssertEqual(exactLayout.configuration.contentInsetsReference, defaultRef)

        func makeReference(reference: UIContentInsetsReference?) -> (UICollectionView, UICollectionViewDiffableDataSource<Int, Int>) {
            let config = UICollectionViewCompositionalLayoutConfiguration()
            if let reference { config.contentInsetsReference = reference }
            let layout = UICollectionViewCompositionalLayout(sectionProvider: { _, env in
                .list(using: UICollectionLayoutListConfiguration(appearance: .insetGrouped), layoutEnvironment: env)
            }, configuration: config)
            let cv = UICollectionView(frame: exact.frame, collectionViewLayout: layout)
            let reg = UICollectionView.CellRegistration<UICollectionViewListCell, Int> { cell, _, _ in
                var content = cell.defaultContentConfiguration()
                content.text = "Row"
                cell.contentConfiguration = content
            }
            let ds = UICollectionViewDiffableDataSource<Int, Int>(collectionView: cv) { view, path, item in
                view.dequeueConfiguredReusableCell(using: reg, for: path, item: item)
            }
            root.view.addSubview(cv)
            var snap = NSDiffableDataSourceSnapshot<Int, Int>()
            snap.appendSections([0]); snap.appendItems([1])
            ds.applySnapshotUsingReloadData(snap)
            return (cv, ds)
        }

        let (handDefault, dsDefault) = makeReference(reference: nil)
        let (handSafeArea, dsSafeArea) = makeReference(reference: .safeArea)
        let (handAutomatic, dsAutomatic) = makeReference(reference: .automatic)
        defer {
            _ = (dsDefault, dsSafeArea, dsAutomatic)
            handDefault.removeFromSuperview()
            handSafeArea.removeFromSuperview()
            handAutomatic.removeFromSuperview()
        }
        window.layoutIfNeeded()
        exact.layoutIfNeeded()
        handDefault.layoutIfNeeded()
        handSafeArea.layoutIfNeeded()
        handAutomatic.layoutIfNeeded()

        let exactCell = try cell(p, 10)
        let defaultCell = try XCTUnwrap(handDefault.cellForItem(at: IndexPath(item: 0, section: 0)))
        let safeAreaCell = try XCTUnwrap(handSafeArea.cellForItem(at: IndexPath(item: 0, section: 0)))
        let automaticCell = try XCTUnwrap(handAutomatic.cellForItem(at: IndexPath(item: 0, section: 0)))
        XCTAssertEqual(safeAreaCell.frame.minX, defaultCell.frame.minX, accuracy: 0.5)
        XCTAssertEqual(automaticCell.frame.minX, defaultCell.frame.minX, accuracy: 0.5)
        XCTAssertEqual(exactCell.frame.minX, defaultCell.frame.minX, accuracy: 0.5,
                       "exact \(exactCell.frame) vs hand-built default \(defaultCell.frame)")
        XCTAssertEqual(exactCell.frame.width, defaultCell.frame.width, accuracy: 0.5,
                       "exact \(exactCell.frame) vs hand-built default \(defaultCell.frame)")

        // Setting an explicit reference and clearing it restores the same shared default.
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["overflow_y": "scroll", "list_insets_reference": "none"]]]))
        XCTAssertEqual(exactLayout.configuration.contentInsetsReference, .none)
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["overflow_y": "scroll"]]]))
        XCTAssertEqual(exactLayout.configuration.contentInsetsReference, defaultRef)
    }

    /// LLP 1123 D13, D15: the side clearance D14's writer allows a list (`BandConsumer.allow`) insets its cards
    /// through the collection's layout margins, as UIKit insets a hand-built list's under that safe area, while its
    /// own safe area stays UIKit's: a reported one UIKit did not give lays the list out again on each frame its bars
    /// move, against a person's pan.
    func testTheSidesAListReachesOverInsetItsCardsAndLeaveItsSafeAreaUIKits() throws {
        let p = presenter(inController: true) { self.model() }
        defer { window.isHidden = true }
        let l = try list(p)
        let safe = l.collection.safeAreaInsets, card = try cell(p, 10).frame
        l.collection.allow(left: 0, right: 84)
        l.collection.layoutIfNeeded()
        XCTAssertEqual(l.collection.safeAreaInsets, safe, "UIKit's own")
        XCTAssertEqual(try cell(p, 10).frame.maxX, card.maxX - max(0, 84 - safe.right), accuracy: 0.5, "the card clears the side")
        XCTAssertEqual(l.collection.consumedBand[1], max(84, safe.right), "the depth the cards are inset from")
        l.collection.allow(left: 0, right: 0)
        l.collection.layoutIfNeeded()
        XCTAssertEqual(try cell(p, 10).frame.maxX, card.maxX, accuracy: 0.5, "and back")
    }

    func testSideReachOnlyRecomputesSectionsWhenItChangesTheEffectiveInset() {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        root.additionalSafeAreaInsets.right = 84
        var sectionLayouts = 0
        let layout = UICollectionViewCompositionalLayout { _, environment in
            sectionLayouts += 1
            return .list(using: UICollectionLayoutListConfiguration(appearance: .insetGrouped), layoutEnvironment: environment)
        }
        let collection = GroupedCollectionView(frame: root.view.bounds, collectionViewLayout: layout)
        let cell = UICollectionView.CellRegistration<UICollectionViewListCell, Int> { _, _, _ in }
        let source = UICollectionViewDiffableDataSource<Int, Int>(collectionView: collection) { view, path, item in
            view.dequeueConfiguredReusableCell(using: cell, for: path, item: item)
        }
        root.view.addSubview(collection)
        var snapshot = NSDiffableDataSourceSnapshot<Int, Int>()
        snapshot.appendSections([0])
        snapshot.appendItems([1])
        source.applySnapshotUsingReloadData(snapshot)
        window.layoutIfNeeded()
        let safe = collection.safeAreaInsets.right
        XCTAssertGreaterThanOrEqual(safe, 84)
        let initialLayouts = sectionLayouts
        XCTAssertGreaterThan(initialLayouts, 0, "UIKit laid out the section")
        collection.allow(left: 0, right: safe - 1)
        collection.layoutIfNeeded()
        XCTAssertEqual(sectionLayouts, initialLayouts, "UIKit's own inset already clears the side")
        collection.allow(left: 0, right: safe + 1)
        collection.layoutIfNeeded()
        let extendedLayouts = sectionLayouts
        XCTAssertGreaterThan(extendedLayouts, initialLayouts, "the extra point needs a section layout")
        collection.allow(left: 0, right: 0)
        collection.layoutIfNeeded()
        XCTAssertGreaterThan(sectionLayouts, extendedLayouts, "clearing the extra point also needs a layout")
    }

    func testARowsMarginsAndBackgroundInsetsReachItsCellThroughItsUpdates() throws {
        let p = presenter { self.model() }
        defer { window.isHidden = true }
        let said: [String: Any] = [
            "text_color": [0, 0, 0, 255],
            "list_cell_margins_top": 4.0, "list_cell_margins_right": 6.0, "list_cell_margins_bottom": 4.0, "list_cell_margins_left": 30.0,
            "list_background_insets_top": 0.0, "list_background_insets_right": 0.0, "list_background_insets_bottom": 0.0, "list_background_insets_left": 12.0,
        ]
        p.apply(wireBatch([["op": "style", "id": 10, "style": said]]))
        let c = try cell(p, 10)
        c.layoutIfNeeded()
        XCTAssertEqual((c.contentConfiguration as? UIListContentConfiguration)?.directionalLayoutMargins,
                       NSDirectionalEdgeInsets(top: 4, leading: 30, bottom: 4, trailing: 6))
        XCTAssertEqual(c.backgroundConfiguration?.backgroundInsets, NSDirectionalEdgeInsets(top: 0, leading: 12, bottom: 0, trailing: 0))
        // UIKit's own update for a pressed row keeps them
        c.isHighlighted = true
        c.layoutIfNeeded()
        XCTAssertEqual(c.backgroundConfiguration?.backgroundInsets.leading, 12)
        c.isHighlighted = false
        // Said no more, UIKit's again
        p.apply(wireBatch([["op": "style", "id": 10, "style": ["text_color": [0, 0, 0, 255]]]]))
        let again = try cell(p, 10)
        again.layoutIfNeeded()
        XCTAssertNotEqual((again.contentConfiguration as? UIListContentConfiguration)?.directionalLayoutMargins.leading, 30)
        XCTAssertNotEqual(again.backgroundConfiguration?.backgroundInsets.leading, 12)
    }

    /// Shrinking a vertical grouped list's width as a side safe area disappears (such as a split detail column
    /// collapsing to compact) must not let UIKit's automatic inset adjustment treat the stale wider content size as
    /// horizontally scrollable, jump `contentOffset.x`, or start an animated bounce-back that freezes vertical
    /// scroll restoration when expanding back.
    func testShrinkingWidthUnderASideSafeAreaKeepsScrollPositionWithoutHorizontalDrift() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "scroll animations run in a scene window") }
        let window = UIWindow(windowScene: scene)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        let host = UIView(frame: CGRect(x: 0, y: 0, width: 951, height: 669))
        root.view.addSubview(host)
        root.additionalSafeAreaInsets = UIEdgeInsets(top: 68, left: 320, bottom: 34, right: 0)
        let layout = UICollectionViewCompositionalLayout { _, environment in
            .list(using: UICollectionLayoutListConfiguration(appearance: .insetGrouped), layoutEnvironment: environment)
        }
        let collection = GroupedCollectionView(frame: host.bounds, collectionViewLayout: layout)
        collection.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        let cell = UICollectionView.CellRegistration<UICollectionViewListCell, Int> { cell, _, item in
            var config = cell.defaultContentConfiguration()
            config.text = "Row \(item)"
            cell.contentConfiguration = config
        }
        let source = UICollectionViewDiffableDataSource<Int, Int>(collectionView: collection) { view, path, item in
            view.dequeueConfiguredReusableCell(using: cell, for: path, item: item)
        }
        host.addSubview(collection)
        var snapshot = NSDiffableDataSourceSnapshot<Int, Int>()
        snapshot.appendSections([0])
        snapshot.appendItems(Array(0..<40))
        source.applySnapshotUsingReloadData(snapshot)
        window.layoutIfNeeded()
        collection.contentOffset = CGPoint(x: 0, y: 18 - collection.adjustedContentInset.top)
        window.layoutIfNeeded()
        XCTAssertEqual(collection.contentOffset.y + collection.adjustedContentInset.top, 18, accuracy: 0.5)
        // Shrink width as the side safe area disappears, matching a split collapsing to compact.
        host.frame = CGRect(x: 0, y: 0, width: 466, height: 678)
        root.additionalSafeAreaInsets = UIEdgeInsets(top: 82, left: 0, bottom: 34, right: 0)
        window.layoutIfNeeded()
        XCTAssertEqual(collection.contentOffset.x, 0, accuracy: 0.5, "width shrink never shifts the vertical list sideways")
        if #available(iOS 17.4, *) {
            XCTAssertFalse(collection.isScrollAnimating, "width shrink starts no horizontal bounce-back animation")
        }
        XCTAssertEqual(collection.contentOffset.y + collection.adjustedContentInset.top, 18, accuracy: 0.5, "scrollTop holds through the shrink")
        // Expand back immediately while a ghost animation would still have been running.
        host.frame = CGRect(x: 0, y: 0, width: 951, height: 669)
        root.additionalSafeAreaInsets = UIEdgeInsets(top: 68, left: 320, bottom: 34, right: 0)
        window.layoutIfNeeded()
        XCTAssertEqual(collection.contentOffset.x, 0, accuracy: 0.5, "expanding back keeps horizontal offset at zero")
        XCTAssertEqual(collection.contentOffset.y + collection.adjustedContentInset.top, 18, accuracy: 0.5, "expanding back keeps scrollTop")
        // Positive horizontal contentInset must also stay non-scrollable when bounds narrow under a side safe area.
        collection.contentInset = UIEdgeInsets(top: 0, left: 16, bottom: 0, right: 16)
        window.layoutIfNeeded()
        collection.contentOffset = CGPoint(x: -16, y: 18 - collection.adjustedContentInset.top)
        host.frame = CGRect(x: 0, y: 0, width: 466, height: 678)
        root.additionalSafeAreaInsets = UIEdgeInsets(top: 82, left: 0, bottom: 34, right: 0)
        window.layoutIfNeeded()
        XCTAssertEqual(collection.contentOffset.x, -16, accuracy: 0.5, "positive horizontal contentInset does not drift sideways")
        if #available(iOS 17.4, *) {
            XCTAssertFalse(collection.isScrollAnimating, "positive horizontal contentInset starts no bounce-back animation")
        }
        XCTAssertEqual(collection.contentOffset.y + collection.adjustedContentInset.top, 18, accuracy: 0.5, "scrollTop holds with positive horizontal contentInset")
    }
}
#endif
