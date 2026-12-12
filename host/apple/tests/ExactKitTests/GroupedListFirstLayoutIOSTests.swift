#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactGroupedLists
@testable import ExactFlights

/// A grouped list laid out for the first time inside an animation UIKit has open, as an inspector's column slides in
/// with its route.
final class GroupedListFirstLayoutIOSTests: GroupedListFixture {
    /// A bare presenter in a window's controller, for a list to mount off the window and then join it
    private func windowedPresenter() -> (Presenter, UIViewController) {
        ExactGroupedLists.install()
        let p = Presenter(), controller = UIViewController()
        let hostWindow = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 600))
        hostWindow.rootViewController = controller
        hostWindow.makeKeyAndVisible()
        controller.view.addSubview(p.viewport)
        p.viewport.frame = hostWindow.bounds
        addTeardownBlock { p.reset(); hostWindow.isHidden = true }
        return (p, controller)
    }

    /// A list no frame has shown lays its cells out at once inside an animation UIKit has open (a column sliding in
    /// with its route), as any view no frame has shown takes its place: its self-sizing cells do not grow from their
    /// estimated size down the list.
    func testAListNoFrameShowedPlacesItsCellsAtOnceInsideAnAnimation() throws {
        let p = presenter { self.model() }
        let l = try list(p)
        XCTAssertFalse(p.showed(try XCTUnwrap(p.views[1])), "no frame has shown the list yet")
        UIView.animate(withDuration: 0.5) {
            l.collection.setNeedsLayout()
            l.collection.layoutIfNeeded()
        }
        XCTAssertFalse(l.collection.visibleCells.isEmpty)
        let moving = l.collection.visibleCells.filter { !($0.layer.animationKeys() ?? []).isEmpty }
        XCTAssertTrue(moving.isEmpty, "\(moving.count) of its cells moved in the animation")
    }

    /// A grouped list mounted inside an off-window container of a windowed presenter (such as search results before
    /// UIKit pushes them into the split's detail column) defers `collection.layoutIfNeeded()` until UIKit attaches
    /// the collection to a window, avoiding premature cell configuration with bare margins and `window == nil`.
    func testOffWindowGroupedListDefersCellConfigurationUntilAttachedToWindow() throws {
        let (p, controller) = windowedPresenter()

        let rowIDs = Array(UInt32(10)..<UInt32(22))
        let listModel = GroupedListModel(style: "inset-grouped", sections: [
            .init(view: 2, header: nil, footer: nil, rows: rowIDs.map { Row(view: $0, custom: true, pressable: true) }),
        ])
        let groupedHost = try XCTUnwrap(p.groupedLists as? GroupedListHost)
        groupedHost.model = { $0 == 1 ? listModel : nil }

        var createOps: [[String: Any]] = [
            ["op": "create", "id": 100, "kind": "view"],
            ["op": "create", "id": 1, "kind": "list", "props": ["listStyle": "inset-grouped"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["semanticTag": "section"]],
            ["op": "create", "id": 3, "kind": "view"],
        ]
        createOps += rowIDs.map { ["op": "create", "id": Int($0), "kind": "button", "handlers": ["press"]] }
        createOps += [
            ["op": "children", "id": 100, "ids": [1]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 3, "ids": rowIDs.map(Int.init)],
            ["op": "roots", "ids": [100]],
            ["op": "frame", "id": 100, "x": 0.0, "y": 0.0, "w": 400.0, "h": 240.0],
        ]
        // Mount root first with empty list box, then move list into an off-window presentation mount before framing.
        p.apply(wireBatch(createOps))
        let owner = try XCTUnwrap(p.views[1])
        let offWindowMount = UIView(frame: CGRect(x: 0, y: 0, width: 400, height: 240))
        offWindowMount.addSubview(owner)
        XCTAssertNil(owner.window)

        var frameOps: [[String: Any]] = [
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 240.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 720.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 720.0],
        ]
        frameOps += rowIDs.enumerated().map { idx, id in
            ["op": "frame", "id": Int(id), "x": 0.0, "y": Double(idx * 60), "w": 360.0, "h": 56.0]
        }
        p.apply(wireBatch(frameOps))

        let groupedList = try XCTUnwrap(groupedHost.lists[1])
        XCTAssertNil(groupedList.collection.window)
        XCTAssertTrue(groupedList.collection.layer.needsLayout(),
                      "off-window grouped list should carry owed layout through UIKit's setNeedsLayout")
        XCTAssertTrue(groupedList.collection.visibleCells.isEmpty)
        XCTAssertTrue(groupedList.carried.isEmpty)

        controller.view.addSubview(offWindowMount)
        offWindowMount.layoutIfNeeded()
        XCTAssertNotNil(groupedList.collection.window)
        XCTAssertFalse(groupedList.collection.visibleCells.isEmpty,
                       "attaching to the window should lay out and configure visible cells")
        XCTAssertLessThan(groupedList.collection.visibleCells.count, rowIDs.count,
                          "window attach should configure only visible cells, not all \(rowIDs.count) rows")
        XCTAssertFalse(groupedList.carried.isEmpty)
    }

    /// Off-window deferred grouped lists must report padding room changes, preserve height invalidations
    /// across window detach/reattach, and materialize before route flights scan endpoints.
    func testOffWindowGroupedListFlushesRoomResizeAndRouteFlightEndpoints() throws {
        ExactFlights.install()
        let (p, controller) = windowedPresenter()

        let rowIDs: [UInt32] = [10, 11, 12]
        let listModel = GroupedListModel(style: "inset-grouped", sections: [
            .init(view: 2, header: nil, footer: nil, rows: rowIDs.map { Row(view: $0, custom: true, pressable: true) }),
        ])
        let groupedHost = try XCTUnwrap(p.groupedLists as? GroupedListHost)
        groupedHost.model = { $0 == 1 ? listModel : nil }

        p.apply(wireBatch([
            ["op": "create", "id": 100, "kind": "view"],
            ["op": "create", "id": 1, "kind": "list", "props": ["listStyle": "inset-grouped"], "handlers": ["scroll"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["semanticTag": "section"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 10, "kind": "button", "handlers": ["press"], "props": ["sharedElement": "hero-row"]],
            ["op": "create", "id": 11, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 12, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 200, "kind": "view"],
            ["op": "create", "id": 201, "kind": "view", "props": ["sharedElement": "hero-row"]],
            ["op": "children", "id": 100, "ids": [1]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 3, "ids": [10, 11, 12]],
            ["op": "children", "id": 200, "ids": [201]],
            ["op": "roots", "ids": [100, 200]],
            ["op": "frame", "id": 100, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 240.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 240.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 360.0, "h": 56.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 60.0, "w": 360.0, "h": 56.0],
            ["op": "frame", "id": 12, "x": 0.0, "y": 120.0, "w": 360.0, "h": 56.0],
            ["op": "frame", "id": 200, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 201, "x": 20.0, "y": 20.0, "w": 100.0, "h": 100.0],
        ]))

        let owner = try XCTUnwrap(p.views[1])
        let groupedList = try XCTUnwrap(groupedHost.lists[1])
        groupedList.collection.layoutIfNeeded()
        XCTAssertNotNil(groupedList.collection.window)
        XCTAssertNotNil(groupedList.carried[10])

        // 1. Detach previously-on-window list into an off-window route container, change padding (roomChanged)
        // and grow row 10's height while changing width.
        let offWindowRoute = UIView(frame: CGRect(x: 0, y: 0, width: 380, height: 300))
        offWindowRoute.addSubview(owner)
        XCTAssertNil(groupedList.collection.window)

        var scrolledY: [Double] = []
        p.onScrolled = { id, _, y in if id == 1 { scrolledY.append(y) } }
        p.apply(wireBatch([
            ["op": "style", "id": 1, "style": ["padding_top": 24.0]],
            contentOp(1, 380, 300, padding: [24, 0, 0, 0]),
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 380.0, "h": 300.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 340.0, "h": 96.0],
        ]))
        XCTAssertEqual(scrolledY.last ?? -1, 24.0, accuracy: 1.0,
                       "off-window padding_top room change must report the updated CSS scroll origin")
        XCTAssertTrue(groupedList.collection.shadowsOwed)
        XCTAssertTrue(groupedList.collection.layer.needsLayout())

        // Reattach to window: UIKit lays out the invalidated collection and casts shadows.
        controller.view.addSubview(offWindowRoute)
        offWindowRoute.layoutIfNeeded()
        XCTAssertFalse(groupedList.collection.shadowsOwed, "window attach must finish shadowsOwed")
        let cell10 = try XCTUnwrap(groupedList.collection.visibleCells.first { ($0 as? GroupedCell)?.row == 10 })
        XCTAssertEqual(cell10.frame.height, 96, accuracy: 2, "previously-on-window cell must adopt its off-window resized height")

        // 1b. Detach again at the SAME width (380), apply a snapshot change (`snapshotApplied == true`) while
        // resizing already-visible row 10 from 96 to 136, and verify reattach adopts 136 instead of clipping at 96.
        let sameWidthOffWindow = UIView(frame: CGRect(x: 0, y: 0, width: 380, height: 300))
        sameWidthOffWindow.addSubview(owner)
        XCTAssertNil(groupedList.collection.window)
        let grownModel = GroupedListModel(style: "inset-grouped", sections: [
            .init(view: 2, header: nil, footer: nil, rows: [10, 11, 12, 13].map { Row(view: $0, custom: true, pressable: true) }),
        ])
        groupedHost.model = { $0 == 1 ? grownModel : nil }
        p.apply(wireBatch([
            ["op": "create", "id": 13, "kind": "button", "handlers": ["press"]],
            ["op": "children", "id": 3, "ids": [10, 11, 12, 13]],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 340.0, "h": 136.0],
            ["op": "frame", "id": 13, "x": 0.0, "y": 220.0, "w": 340.0, "h": 56.0],
        ]))
        XCTAssertTrue(groupedList.collection.layer.needsLayout())
        controller.view.addSubview(sameWidthOffWindow)
        sameWidthOffWindow.layoutIfNeeded()
        let resizedCell10 = try XCTUnwrap(groupedList.collection.visibleCells.first { ($0 as? GroupedCell)?.row == 10 })
        XCTAssertEqual(resizedCell10.frame.height, 136, accuracy: 2,
                       "same-width off-window snapshotApplied + row resize must not drop height invalidation")

        // 2. A route flight targeting a row of a fresh off-window deferred grouped list must materialize that list
        // without consuming `shadowsOwed` before it enters a window, and leave a list with no candidate unconfigured.
        let leavingRoute = try XCTUnwrap(p.views[200])
        let offWindowArriving = UIView(frame: CGRect(x: 0, y: 0, width: 380, height: 300))
        let arrivingModel = GroupedListModel(style: "inset-grouped", sections: [
            .init(view: 302, header: nil, footer: nil, rows: [Row(view: 310, custom: true, pressable: true)]),
        ])
        let plainModel = GroupedListModel(style: "inset-grouped", sections: [
            .init(view: 402, header: nil, footer: nil, rows: [Row(view: 410, custom: true, pressable: true)]),
        ])
        let models: [UInt32: GroupedListModel] = [1: listModel, 301: arrivingModel, 401: plainModel]
        groupedHost.model = { models[$0] }
        p.apply(wireBatch([
            ["op": "create", "id": 301, "kind": "list", "props": ["listStyle": "inset-grouped"]],
            ["op": "create", "id": 302, "kind": "view", "props": ["semanticTag": "section"]],
            ["op": "create", "id": 303, "kind": "view"],
            ["op": "create", "id": 310, "kind": "button", "handlers": ["press"], "props": ["sharedElement": "hero-row"]],
            ["op": "create", "id": 401, "kind": "list", "props": ["listStyle": "inset-grouped"]],
            ["op": "create", "id": 402, "kind": "view", "props": ["semanticTag": "section"]],
            ["op": "create", "id": 403, "kind": "view"],
            ["op": "create", "id": 410, "kind": "button", "handlers": ["press"]],
            ["op": "children", "id": 301, "ids": [302]],
            ["op": "children", "id": 302, "ids": [303]],
            ["op": "children", "id": 303, "ids": [310]],
            ["op": "children", "id": 401, "ids": [402]],
            ["op": "children", "id": 402, "ids": [403]],
            ["op": "children", "id": 403, "ids": [410]],
        ]))
        offWindowArriving.addSubview(try XCTUnwrap(p.views[301]))
        offWindowArriving.addSubview(try XCTUnwrap(p.views[401]))
        p.apply(wireBatch([
            ["op": "style", "id": 301, "style": ["padding_top": 16.0]],
            contentOp(301, 380, 300, padding: [16, 0, 0, 0]),
            ["op": "frame", "id": 301, "x": 0.0, "y": 0.0, "w": 380.0, "h": 300.0],
            ["op": "frame", "id": 302, "x": 0.0, "y": 0.0, "w": 380.0, "h": 120.0],
            ["op": "frame", "id": 303, "x": 0.0, "y": 0.0, "w": 380.0, "h": 120.0],
            ["op": "frame", "id": 310, "x": 0.0, "y": 0.0, "w": 340.0, "h": 56.0],
            ["op": "frame", "id": 401, "x": 0.0, "y": 0.0, "w": 380.0, "h": 300.0],
            ["op": "frame", "id": 402, "x": 0.0, "y": 0.0, "w": 380.0, "h": 120.0],
            ["op": "frame", "id": 403, "x": 0.0, "y": 0.0, "w": 380.0, "h": 120.0],
            ["op": "frame", "id": 410, "x": 0.0, "y": 0.0, "w": 340.0, "h": 56.0],
        ]))
        let arrivingList = try XCTUnwrap(groupedHost.lists[301]), plainList = try XCTUnwrap(groupedHost.lists[401])
        XCTAssertTrue(arrivingList.carried.isEmpty, "deferred off-window list has not carried rows yet")
        XCTAssertTrue(arrivingList.collection.shadowsOwed)

        p.holdFlights(leaving: leavingRoute, arriving: offWindowArriving, zoom: nil)
        XCTAssertNotNil(arrivingList.carried[310], "route flight inspection must materialize deferred grouped list so custom row 310 is carried")
        XCTAssertTrue(arrivingList.collection.shadowsOwed,
                      "off-window flight materialization must keep shadowsOwed until the list enters a window")
        XCTAssertTrue(plainList.collection.visibleCells.isEmpty && plainList.carried.isEmpty,
                      "route flight must not materialize a deferred off-window grouped list with no sharedElement candidate")
        XCTAssertTrue(plainList.collection.shadowsOwed)
        let holds = try XCTUnwrap((p.flightHost as? BuiltInFlights)?.holds)
        XCTAssertEqual(holds.count, 1, "route flight must find and hold the sharedElement pair into the grouped-list row")

        controller.view.addSubview(offWindowArriving)
        offWindowArriving.layoutIfNeeded()
        XCTAssertFalse(arrivingList.collection.shadowsOwed, "window attach must finish shadowsOwed")
    }
}
#endif
