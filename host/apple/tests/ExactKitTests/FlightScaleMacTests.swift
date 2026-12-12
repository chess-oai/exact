#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactFlights

/// LLP 1013.000 D4.4 as amended (2026-10-05), on AppKit (`FlightScaleIOSTests`):
/// a flying view that is not an image keeps its own layout and is scaled
/// whole, its layer included, in a clip that is the shown box.
final class FlightScaleMacTests: XCTestCase {
    func testSiblingChangesDuringAFlightPreserveLandingAndKeyViewOrder() throws {
        _ = NSApplication.shared
        let preferences = DisplayPreferences.agent
        DisplayPreferences.agent = (false, false)
        defer { DisplayPreferences.agent = preferences }
        let cases: [(ids: [Int], exiting: Bool, flying: [Int])] = [
            ([4, 2, 3], false, [3]), ([5, 2, 3, 4], false, [3]), ([2, 3], false, [3]),
            ([4, 2, 3], true, [3]), ([4, 2, 3], true, [3, 4]),
        ]
        for (ids, exiting, flying) in cases {
            let p = Presenter()
            defer { p.reset() }
            p.viewport.frame = NSRect(x: 0, y: 0, width: 400, height: 300)
            let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.autorecalculatesKeyViewLoop = false
            window.contentView = p.viewport
            defer { window.close() }
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view"],
                ["op": "create", "id": 9, "kind": "view"],
                ["op": "create", "id": 2, "kind": "input"],
                ["op": "create", "id": 3, "kind": "input"],
                ["op": "create", "id": 4, "kind": "input"],
                ["op": "create", "id": 5, "kind": "input"],
                ["op": "create", "id": 6, "kind": "view"],
                ["op": "children", "id": 1, "ids": exiting ? [2, 3, 6, 4] : [2, 3, 4]],
                ["op": "roots", "ids": [1, 9]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 300],
                ["op": "frame", "id": 9, "x": 300, "y": 200, "w": 50, "h": 30],
            ] + (2...5).map { ["op": "frame", "id": $0, "x": 10, "y": 10, "w": 200, "h": 30] }))
            let parent = try XCTUnwrap(p.views[1])
            let arriver = try XCTUnwrap(p.views[3])
            let decoration = NSView()
            parent.container.addSubview(decoration, positioned: .below, relativeTo: nil)
            p.apply(wireBatch(flying.map { ["op": "flight", "id": $0, "from": 9] } +
                (exiting ? [["op": "exit", "id": 6]] : [])))
            let slot = try XCTUnwrap(p.flights[3]?.slot)
            let overlay = try XCTUnwrap(p.flights[3]?.container)
            XCTAssertTrue(slot.superview === parent.container)
            XCTAssertTrue(p.isFlying(arriver))

            p.apply(wireBatch([["op": "children", "id": 1, "ids": ids]]))
            var expected = ids
            if exiting { expected.insert(6, at: 2) }
            let peers = parent.container.subviews.filter { $0 is NodeView || $0 is FlightSlot }
            XCTAssertEqual(peers.firstIndex { $0 === slot }, expected.firstIndex(of: 3))
            XCTAssertTrue(parent.container.subviews.first === decoration)
            XCTAssertTrue(window.contentView?.subviews.last === overlay, "the flight overlay stays above the viewport's content")
            p.apply(wireBatch(flying.reversed().map { ["op": "land", "id": $0] }))
            XCTAssertEqual(parent.container.subviews.compactMap { ($0 as? NodeView)?.id }, expected.map(UInt32.init))
            XCTAssertTrue(parent.container.subviews.first === decoration)
            if exiting {
                let ghost = try XCTUnwrap(parent.container.subviews.compactMap { $0 as? NodeView }.first { $0.id == 6 })
                XCTAssertTrue(ghost.paintGhost)
                XCTAssertGreaterThan(ghost.paintZPosition, arriver.paintZPosition)
            }
            p.syncKeyViewLoop()
            let stops = try ids.map { p.keyView(of: try XCTUnwrap(p.views[UInt32($0)])) }
            XCTAssertTrue(p.viewport.nextValidKeyView === stops.first)
            for (index, stop) in stops.enumerated() {
                XCTAssertTrue(stop.nextValidKeyView === stops[(index + 1) % stops.count], "Tab order for \(ids)")
            }
            let front = try XCTUnwrap(p.views[UInt32(ids.last!)])
            let hit = try XCTUnwrap(parent.hitTest(NSPoint(x: 20, y: 20)))
            XCTAssertTrue(hit === front || hit.isDescendant(of: front), "the last equal-rank sibling receives the hit")
        }
    }

    func testACardFliesScaledWholeInItsClipAndLandsAtItsLayout() throws {
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 402, height: 874), styleMask: [.borderless], backing: .buffered, defer: false)
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        let thumb = NodeView(id: 1, kind: "view", presenter: p)
        p.views[1] = thumb; content.addSubview(thumb)
        thumb.frame = NSRect(x: 300, y: 600, width: 56, height: 84)
        let card = NodeView(id: 2, kind: "view", presenter: p)
        p.views[2] = card; content.addSubview(card)
        card.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
        card.applyStyle(["border_radius_top_left": 40, "border_radius_top_right": 40, "border_radius_bottom_left": 40, "border_radius_bottom_right": 40])
        let text = NodeView(id: 3, kind: "view", presenter: p)
        p.views[3] = text; card.container.addSubview(text)
        text.frame = NSRect(x: 100, y: 300, width: 200, height: 40)
        var op = BatchOp(op: .flight, nodeID: 2)
        op.payload["from"] = NSNumber(value: 1)
        p.beginFlight(op)
        p.presentFlight(2, 0.5)
        p.flightsBatchApplied()
        // Halfway from (300, 600, 56, 84) to (0, 62, 402, 714) in the
        // unflipped content view: from y 190 to 98 in the flipped flight layer.
        let clip = try XCTUnwrap(card.superview as? FlightClip)
        XCTAssertEqual(clip.frame, NSRect(x: 150, y: 144, width: 229, height: 399))
        XCTAssertEqual(clip.layer?.masksToBounds, true)
        XCTAssertEqual(clip.layer?.cornerRadius ?? 0, 20, accuracy: 0.01, "0 and 40 mixed")
        // AppKit's geometry knows nothing of a layer's scale: the card keeps
        // its own frame at the clip's top left, and its layer is scaled about
        // that origin, so what Core Animation draws is the card scaled whole.
        let s = 229.0 / 402.0
        let cardLayer = try XCTUnwrap(card.layer)
        XCTAssertEqual(card.frame, NSRect(x: 0, y: 0, width: 402, height: 714), "its own size: its surface as laid out")
        XCTAssertEqual(cardLayer.anchorPoint, .zero)
        XCTAssertEqual(cardLayer.affineTransform(), CGAffineTransform(scaleX: s, y: s))
        XCTAssertEqual(text.frame, NSRect(x: 100, y: 300, width: 200, height: 40), "its child at its laid-out place, inside the scale")
        // AppKit laying the card out again keeps the flight's scale.
        card.needsLayout = true; card.layoutSubtreeIfNeeded()
        XCTAssertEqual(cardLayer.affineTransform(), CGAffineTransform(scaleX: s, y: s))
        p.landFlight(try XCTUnwrap(p.flights[2]))
        XCTAssertNil(clip.superview, "the clip goes")
        XCTAssertEqual(card.frame, NSRect(x: 0, y: 62, width: 402, height: 714))
        XCTAssertEqual(cardLayer.affineTransform(), .identity, "unscaled again")
    }

    /// A card that plays a transform animation flies by the flight's scale
    /// alone, about its top left: the animation comes off for the flight and
    /// goes back on, about the card's centre, when it lands.
    func testAFlightOwnsTheTransformOfACardThatAnimatesIt() throws {
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 402, height: 874), styleMask: [.borderless], backing: .buffered, defer: false)
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        let thumb = NodeView(id: 1, kind: "view", presenter: p)
        p.views[1] = thumb; content.addSubview(thumb)
        thumb.frame = NSRect(x: 300, y: 600, width: 56, height: 84)
        let card = NodeView(id: 2, kind: "view", presenter: p)
        p.views[2] = card; content.addSubview(card)
        card.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
        let key = "pulse#0#transform.scale.x"
        p.apply(wireBatch([["op": "animations", "id": 2, "specs": [["id": key, "k": "transform.scale.x", "s": 0.0, "dl": 0.0,
            "d": 1.0, "n": -1.0, "t": [0.0, 1.0], "v": [0.5, 1.5], "c": [], "fill": 0.0]]]]))
        let cardLayer = try XCTUnwrap(card.layer)
        XCTAssertNotNil(cardLayer.animation(forKey: key))
        XCTAssertEqual(cardLayer.anchorPoint, CGPoint(x: 0.5, y: 0.5))
        var op = BatchOp(op: .flight, nodeID: 2)
        op.payload["from"] = NSNumber(value: 1)
        p.beginFlight(op); p.presentFlight(2, 0.5); p.flightsBatchApplied()
        let s = 229.0 / 402.0
        XCTAssertNil(cardLayer.animation(forKey: key), "the flight's scale is the card's whole transform")
        XCTAssertEqual(cardLayer.anchorPoint, .zero)
        XCTAssertEqual(cardLayer.position, .zero, "at the clip's top left")
        XCTAssertEqual(cardLayer.affineTransform(), CGAffineTransform(scaleX: s, y: s))
        p.landFlight(try XCTUnwrap(p.flights[2]))
        XCTAssertNotNil(cardLayer.animation(forKey: key), "it plays again once landed")
        XCTAssertEqual(cardLayer.anchorPoint, CGPoint(x: 0.5, y: 0.5))
        XCTAssertEqual(cardLayer.position, CGPoint(x: card.frame.midX, y: card.frame.midY))
        XCTAssertEqual(cardLayer.affineTransform(), .identity)
    }

    /// A card that starts to leave while it flies is released and flies on;
    /// destroyed, nothing of the flight's hold on its transform is kept.
    func testACardDestroyedInFlightLeavesNoAnimationStateBehind() throws {
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 402, height: 874), styleMask: [.borderless], backing: .buffered, defer: false)
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        let thumb = NodeView(id: 1, kind: "view", presenter: p)
        p.views[1] = thumb; content.addSubview(thumb)
        thumb.frame = NSRect(x: 300, y: 600, width: 56, height: 84)
        let card = NodeView(id: 2, kind: "view", presenter: p)
        p.views[2] = card; content.addSubview(card)
        card.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
        var op = BatchOp(op: .flight, nodeID: 2)
        op.payload["from"] = NSNumber(value: 1)
        p.beginFlight(op); p.presentFlight(2, 0.5); p.flightsBatchApplied()
        p.apply(wireBatch([["op": "exit", "id": 2]]))
        p.presentFlight(2, 0.75); p.flightsBatchApplied()
        p.apply(wireBatch([["op": "destroy", "id": 2]]))
        XCTAssertNil(p.flights[2])
        XCTAssertFalse(p.boxAnimations.tracks(2))
    }

    /// Caught mid-way, a flight flies on from its clip as shown, its rect and
    /// radius, with the content view unlayered as in an app: AppKit's
    /// geometry, which knows nothing of the card's scale, is the clip's.
    /// Its place gone before it lands, it goes back to the parent it flew
    /// from, where it lay at lift or where a frame op in flight put it,
    /// unscaled, and the clip goes, as on UIKit (`FlightScaleIOSTests`): the
    /// flight layer takes no clicks (LLP 1156.008.001 A2).
    func testAnInterruptedFlightAndALandingWithoutItsPlace() throws {
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 402, height: 874), styleMask: [.borderless], backing: .buffered, defer: false)
        let content = try XCTUnwrap(window.contentView)
        let thumb = NodeView(id: 1, kind: "view", presenter: p)
        p.views[1] = thumb; content.addSubview(thumb)
        thumb.frame = NSRect(x: 300, y: 600, width: 56, height: 84)
        let card = NodeView(id: 2, kind: "view", presenter: p)
        p.views[2] = card; content.addSubview(card)
        card.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
        card.applyStyle(["border_radius_top_left": 40, "border_radius_top_right": 40, "border_radius_bottom_left": 40, "border_radius_bottom_right": 40])
        var op = BatchOp(op: .flight, nodeID: 2)
        op.payload["from"] = NSNumber(value: 1)
        p.beginFlight(op); p.presentFlight(2, 0.5); p.flightsBatchApplied()
        let clip = try XCTUnwrap(card.superview as? FlightClip)
        let other = NodeView(id: 4, kind: "view", presenter: p)
        p.views[4] = other; content.addSubview(other)
        other.frame = NSRect(x: 10, y: 10, width: 100, height: 100)
        var again = BatchOp(op: .flight, nodeID: 4)
        again.payload["from"] = NSNumber(value: 2)
        p.beginFlight(again)
        let source = try XCTUnwrap(p.flights[4]?.source)
        XCTAssertEqual(source.rect.width, 229, accuracy: 0.01, "the clip's width, not the card's 402")
        XCTAssertEqual(source.rect.height, 399, accuracy: 0.01)
        XCTAssertEqual(source.radius, 20, accuracy: 0.01)
        let flight = try XCTUnwrap(p.flights[2])
        flight.slot?.removeFromSuperview()
        p.landFlight(flight)
        XCTAssertNil(clip.superview, "the clip goes")
        XCTAssertNil(card.flightLook)
        XCTAssertEqual(card.layer?.affineTransform() ?? .identity, .identity, "unscaled")
        XCTAssertTrue(card.superview === content, "in the parent it flew from")
        XCTAssertEqual(card.frame, NSRect(x: 0, y: 62, width: 402, height: 714), "where it lay at lift")
        // The flight begun from the card never lifted: landing it moves nothing.
        p.landFlight(try XCTUnwrap(p.flights[4]))
        XCTAssertTrue(other.superview === content)

        p.beginFlight(op); p.presentFlight(2, 0.5); p.flightsBatchApplied()
        let moved = NSRect(x: 20, y: 80, width: 300, height: 500)
        p.applyFrame(card, moved)
        XCTAssertTrue(card.superview is FlightClip, "a frame op in flight goes to its slot")
        let second = try XCTUnwrap(p.flights[2])
        second.slot?.removeFromSuperview()
        p.landFlight(second)
        XCTAssertTrue(card.superview === content)
        XCTAssertEqual(card.frame, moved, "where the frame op put it")
    }

    /// The arriver's corners as its style says when it lands, not as they
    /// were at lift (`FlightScaleIOSTests`): a clipping box rounded in flight
    /// carries its radius on its layer once landed, and one whose radius
    /// changed in flight carries the new one, with or without its place.
    func testALandedArriverTakesTheCornersItsStyleGaveItInFlight() throws {
        func round(_ r: Double) -> NodeStyle {
            ["overflow_x": .string("hidden"), "overflow_y": .string("hidden"),
             "border_radius_top_left": .number(r), "border_radius_top_right": .number(r), "border_radius_bottom_left": .number(r), "border_radius_bottom_right": .number(r)]
        }
        func land(lifting from: Double, styled to: Double, keepPlace: Bool) throws -> CGFloat {
            let p = Presenter()
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 402, height: 874), styleMask: [.borderless], backing: .buffered, defer: false)
            let content = try XCTUnwrap(window.contentView)
            content.wantsLayer = true
            let thumb = NodeView(id: 1, kind: "view", presenter: p)
            p.views[1] = thumb; content.addSubview(thumb)
            thumb.frame = NSRect(x: 300, y: 600, width: 56, height: 84)
            let card = NodeView(id: 2, kind: "view", presenter: p)
            p.views[2] = card; content.addSubview(card)
            card.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
            card.applyStyle(round(from)); card.applyBoxLayer()
            var op = BatchOp(op: .flight, nodeID: 2)
            op.payload["from"] = NSNumber(value: 1)
            p.beginFlight(op); p.presentFlight(2, 0.5); p.flightsBatchApplied()
            card.applyStyle(round(to))
            card.applyBoxLayer()
            let flight = try XCTUnwrap(p.flights[2])
            if !keepPlace { flight.slot?.removeFromSuperview() }
            p.landFlight(flight)
            XCTAssertNil(card.flightLook)
            return card.layer?.cornerRadius ?? -1
        }
        XCTAssertEqual(try land(lifting: 0, styled: 18, keepPlace: true), 18, accuracy: 0.01, "rounded in flight")
        XCTAssertEqual(try land(lifting: 40, styled: 18, keepPlace: true), 18, accuracy: 0.01, "the new radius, not the lift's")
        XCTAssertEqual(try land(lifting: 0, styled: 18, keepPlace: false), 18, accuracy: 0.01, "landed without its place")
    }

    /// Its clip as its style says when it lands: an image's interpolated
    /// radius, on a backing layer, clipped it, and it lands unclipped with its
    /// overflow visible; a box whose overflow changed in flight keeps the new
    /// one, its radius on its layer only where it clips; a scroller that
    /// reaches leaves the clip to its scroll view (`clipsItself`).
    func testALandedArriverTakesTheClipItsStyleGivesIt() throws {
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 402, height: 874), styleMask: [.borderless], backing: .buffered, defer: false)
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        let thumb = NodeView(id: 1, kind: "view", presenter: p)
        p.views[1] = thumb; content.addSubview(thumb)
        thumb.frame = NSRect(x: 300, y: 600, width: 56, height: 84)
        thumb.applyStyle(["border_radius_top_left": 12, "border_radius_top_right": 12, "border_radius_bottom_left": 12, "border_radius_bottom_right": 12])
        let photo = NodeView(id: 6, kind: "image", presenter: p)
        p.views[6] = photo; content.addSubview(photo)
        photo.frame = NSRect(x: 0, y: 100, width: 402, height: 300)
        var op = BatchOp(op: .flight, nodeID: 6)
        op.payload["from"] = NSNumber(value: 1)
        p.beginFlight(op); p.presentFlight(6, 0.5); p.flightsBatchApplied()
        XCTAssertEqual(photo.layer?.masksToBounds, true, "flying clipped")
        p.landFlight(try XCTUnwrap(p.flights[6]))
        XCTAssertEqual(photo.layer?.masksToBounds, false, "its overflow is visible")
        XCTAssertFalse(photo.clipsToBounds)
        func style(_ o: String) -> NodeStyle {
            ["overflow_x": .string(o), "overflow_y": .string(o), "border_radius_top_left": 18, "border_radius_top_right": 18, "border_radius_bottom_left": 18, "border_radius_bottom_right": 18]
        }
        for (from, to) in [("hidden", "visible"), ("visible", "hidden")] {
            let card = NodeView(id: 2, kind: "view", presenter: p)
            p.views[2] = card; content.addSubview(card)
            card.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
            card.applyStyle(style(from)); card.applyBoxLayer()
            var fly = BatchOp(op: .flight, nodeID: 2)
            fly.payload["from"] = NSNumber(value: 1)
            p.beginFlight(fly); p.presentFlight(2, 0.5); p.flightsBatchApplied()
            card.applyStyle(style(to)); card.applyBoxLayer()
            p.landFlight(try XCTUnwrap(p.flights[2]))
            XCTAssertEqual(card.layer?.masksToBounds, to == "hidden", "\(from) → \(to) in flight")
            XCTAssertEqual(card.layer?.cornerRadius ?? -1, to == "hidden" ? 18 : 0, accuracy: 0.01, "its radius on its layer only where it clips")
            card.removeFromSuperview()
        }
        let pane = NodeView(id: 3, kind: "view", presenter: p)
        p.views[3] = pane; content.addSubview(pane)
        pane.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
        pane.applyStyle(["overflow_x": .string("hidden"), "overflow_y": .string("auto")]); pane.applyBoxLayer()
        pane.setReach(NSEdgeInsets(top: 20, left: 0, bottom: 0, right: 0))
        XCTAssertFalse(pane.clipsToBounds)
        var fly = BatchOp(op: .flight, nodeID: 3)
        fly.payload["from"] = NSNumber(value: 1)
        p.beginFlight(fly); p.presentFlight(3, 0.5); p.flightsBatchApplied()
        p.landFlight(try XCTUnwrap(p.flights[3]))
        XCTAssertFalse(pane.clipsToBounds, "the strip its reach draws is not cut off")
        XCTAssertEqual(pane.layer?.masksToBounds, false)
    }

    func testZoomableScrollerKeepsZoomWhileItsOnlyChildFlies() throws {
        _ = NSApplication.shared
        let preferences = DisplayPreferences.agent
        DisplayPreferences.agent = (false, false)
        defer { DisplayPreferences.agent = preferences }
        let p = Presenter()
        defer { p.reset() }
        p.viewport.frame = NSRect(x: 0, y: 0, width: 400, height: 400)
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        defer { window.close() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "scroll",
             "props": ["scrollZoom": "2"],
             "style": ["overflow_x": "auto", "overflow_y": "auto", "min_zoom": 1.0, "max_zoom": 4.0]],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 300, "h": 300],
            ["op": "content", "id": 3, "w": 200, "h": 200],
            ["op": "frame", "id": 4, "x": 20, "y": 20, "w": 200, "h": 200],
        ]))
        let scroller = try XCTUnwrap(p.views[3])
        let sv = try XCTUnwrap(scroller.scroll)
        let child = try XCTUnwrap(p.views[4])
        XCTAssertEqual(sv.magnification, 2, accuracy: 0.01)
        XCTAssertTrue(sv.zoom?.child === child)

        // Start a flight on the scroller's only child, then apply another batch so `settleZoom` runs mid-flight.
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        XCTAssertTrue(p.isFlying(child))
        p.apply(wireBatch([
            ["op": "frame", "id": 4, "x": 20, "y": 20, "w": 220, "h": 220],
            ["op": "content", "id": 3, "w": 220, "h": 220],
        ]))
        XCTAssertNotNil(sv.zoom, "flying the sole child must not drop zoom")
        XCTAssertEqual(sv.magnification, 2, accuracy: 0.01, "zoom scale stays at 2 while the child flies")
        XCTAssertTrue(sv.zoom?.child === child)
        XCTAssertEqual(p.flights[4]?.slot?.frame, NSRect(x: 0, y: 0, width: 220, height: 220),
                       "flying zoomed child's slot keeps document origin (0, 0)")

        // Adding a second sibling alongside the flying child still drops zoom (two children cannot zoom).
        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "view"],
            ["op": "children", "id": 3, "ids": [4, 5]],
            ["op": "frame", "id": 5, "x": 0, "y": 220, "w": 100, "h": 40],
        ]))
        XCTAssertNil(sv.zoom, "a second child alongside a flying child drops zoom")
        XCTAssertEqual(sv.magnification, 1, accuracy: 0.01)

        // Removing the extra sibling and landing restores zoom cleanly.
        p.apply(wireBatch([
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "destroy", "id": 5],
            ["op": "land", "id": 4],
            ["op": "props", "id": 3, "set": ["scrollZoom": "2.5"]],
        ]))
        XCTAssertFalse(p.isFlying(child))
        XCTAssertEqual(sv.magnification, 2.5, accuracy: 0.01)
        XCTAssertTrue(sv.zoom?.child === child)
    }
}
#endif
