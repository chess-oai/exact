#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

/// LLP 1005 §3 / #2778 Behaviour 4 on AppKit: removing or moving a pressed
/// descendant keeps a mounted ancestor's pointer drag alive through `pointermove`
/// and the real `pointerup` (or `pointercancel`), retires press feedback on the
/// departed child, clears `pointerSource` when the sole holder leaves, and
/// cancels surviving holders when a begun `pan` node retires or becomes inert.
final class PointerHolderMacTests: XCTestCase {
    private func mouse(_ type: NSEvent.EventType, at point: NSPoint, in window: NSWindow, button: Int = 0, timestamp: TimeInterval = ProcessInfo.processInfo.systemUptime) throws -> NSEvent {
        let pressure: Float = [.leftMouseUp, .rightMouseUp, .otherMouseUp, .mouseMoved].contains(type) ? 0 : 1
        let event = try XCTUnwrap(NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [], timestamp: timestamp,
            windowNumber: window.windowNumber, context: nil, eventNumber: 1,
            clickCount: type == .mouseMoved ? 0 : 1, pressure: pressure
        ))
        return event
    }

    private func center(_ view: NSView) -> NSPoint {
        view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
    }

    private func slotString(_ f: SheetFixture, _ name: String) -> String {
        let reply = f.session.agent(#"{"op":"state"}"#)
        let json = try? JSONSerialization.jsonObject(with: Data(reply.utf8)) as? [String: Any]
        return ((json?["slots"] as? [String: Any])?[name] as? String) ?? ""
    }

    private func slotNumber(_ f: SheetFixture, _ name: String) -> Double {
        let reply = f.session.agent(#"{"op":"state"}"#)
        let json = try? JSONSerialization.jsonObject(with: Data(reply.utf8)) as? [String: Any]
        return ((json?["slots"] as? [String: Any])?[name] as? NSNumber)?.doubleValue ?? -1
    }

    func testMountedBoardSurvivesChildAndLabelMoveOnMoveAndDown() throws {
        clicksArriveAsInTheKeyWindow()
        let page = """
        component App
          state moveOnDown = false
          state moved = false
          state log = ""
          state cardPresses = 0
          state donePresses = 0
          state peerMoves = 0
          action down(e: PointerEvent)
            log = `${log} d`
            if moveOnDown
              moved = true
          action movedBy(e: PointerEvent)
            log = `${log} m`
            if !moved
              moved = true
          action up(e: PointerEvent)
            log = `${log} u`
          action cancel(e: PointerEvent)
            log = `${log} c`
          action pressCard
            cardPresses = cardPresses + 1
          action pressDone
            donePresses = donePresses + 1
          action peerMove(e: PointerEvent)
            peerMoves = peerMoves + 1
          action armDownMove
            moveOnDown = true
          view
            column gap=8 padding=8 width=460 height=260
              row testId="board" gap=12 width=340 height=100 pointerdown=down pointermove=movedBy pointerup=up pointercancel=cancel
                column testId="todo" width=150 height=90
                  for k in (moved ? [] : ["card"]) key=k
                    box testId="card" width=120 height=60 press=pressCard
                      text "Card" testId="label"
                column testId="done" width=150 height=90
                  for k in (moved ? ["card"] : []) key=k
                    box testId="card-done" width=120 height=60 press=pressDone
                      text "Card"
              box testId="peer" width=200 height=40 pointermove=peerMove
              button "ArmDown" testId="arm-down" press=armDownMove width=100 height=28
        """
        // Subcase A: press lands on nested `label` inside `card`; `pointermove` moves `card` from `todo` to `done`.
        do {
            let f = try SheetFixture(page: page, size: CGSize(width: 500, height: 320))
            defer { f.close() }
            f.window.orderFront(nil)
            let label = try f.node("label")
            let done = try f.node("done")
            let peer = try f.node("peer")
            let start = center(label)
            let overDone = center(done)
            let overPeer = center(peer)

            NSApp.sendEvent(try mouse(.leftMouseDown, at: start, in: f.window))
            f.settle()
            XCTAssertTrue(f.presenter.pointerSource === label)
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: start.x + 15, y: start.y), in: f.window))
            f.settle()
            XCTAssertNil(f.presenter.views.values.first { $0.props["testId"] == "card" })
            XCTAssertNil(label.window, "removing parent card detaches child label from window")

            // Further drags over `done` and `peer` still reach `board` via local monitor, with zero free hover on `peer`.
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: overDone, in: f.window))
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: overPeer, in: f.window))
            f.presenter.trackPointer(try mouse(.mouseMoved, at: overPeer, in: f.window))
            NSApp.sendEvent(try mouse(.leftMouseUp, at: overDone, in: f.window))
            f.settle()

            XCTAssertEqual(slotString(f, "log"), " d m m m u")
            XCTAssertEqual(slotNumber(f, "cardPresses"), 0)
            XCTAssertEqual(slotNumber(f, "donePresses"), 0)
            XCTAssertEqual(slotNumber(f, "peerMoves"), 0)
            XCTAssertNil(f.presenter.pointerSource)
            XCTAssertFalse(f.presenter.pointerHolds)

            // Fresh click on `card-done` afterwards works normally.
            let cardDone = try f.node("card-done")
            let doneAt = center(cardDone)
            NSApp.sendEvent(try mouse(.leftMouseDown, at: doneAt, in: f.window))
            NSApp.sendEvent(try mouse(.leftMouseUp, at: doneAt, in: f.window))
            f.settle()
            XCTAssertEqual(slotNumber(f, "donePresses"), 1)
            XCTAssertEqual(slotString(f, "log"), " d m m m u d u")
        }

        // Subcase B: `pointerdown` synchronously moves `card` before any drag.
        do {
            let f = try SheetFixture(page: page, size: CGSize(width: 500, height: 320))
            defer { f.close() }
            f.window.orderFront(nil)
            try f.press("arm-down")
            let label = try f.node("label")
            let start = center(label)

            NSApp.sendEvent(try mouse(.leftMouseDown, at: start, in: f.window))
            f.settle()
            XCTAssertNil(f.presenter.views.values.first { $0.props["testId"] == "card" })
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: start.x + 20, y: start.y), in: f.window))
            NSApp.sendEvent(try mouse(.leftMouseUp, at: NSPoint(x: start.x + 20, y: start.y), in: f.window))
            f.settle()

            XCTAssertEqual(slotString(f, "log"), " d m u")
            XCTAssertEqual(slotNumber(f, "cardPresses"), 0)
            XCTAssertEqual(slotNumber(f, "donePresses"), 0)
            XCTAssertNil(f.presenter.pointerSource)
        }
    }

    func testCancellationAfterChildRemovalDeliversPointerCancelAtLastPoint() throws {
        clicksArriveAsInTheKeyWindow()
        let page = """
        component App
          state showCard = true
          state log = ""
          action down(e: PointerEvent)
            log = `${log} d`
          action moved(e: PointerEvent)
            log = `${log} m(${round(e.clientX)})`
            showCard = false
          action up(e: PointerEvent)
            log = `${log} u`
          action cancel(e: PointerEvent)
            log = `${log} c(${round(e.clientX)})`
          view
            column padding=8 width=400 height=200
              row testId="board" width=320 height=120 pointerdown=down pointermove=moved pointerup=up pointercancel=cancel
                if showCard
                  box testId="card" width=120 height=60
                    text "Card" testId="label"
        """
        let f = try SheetFixture(page: page, size: CGSize(width: 420, height: 240))
        defer { f.close() }
        f.window.orderFront(nil)
        let label = try f.node("label")
        let start = center(label)
        let drag1 = NSPoint(x: start.x + 20, y: start.y)
        let drag2 = NSPoint(x: start.x + 55, y: start.y)

        NSApp.sendEvent(try mouse(.leftMouseDown, at: start, in: f.window))
        NSApp.sendEvent(try mouse(.leftMouseDragged, at: drag1, in: f.window))
        f.settle()
        XCTAssertNil(label.window)
        NSApp.sendEvent(try mouse(.leftMouseDragged, at: drag2, in: f.window))
        f.presenter.mouseLayoutPan.systemCancel()
        NSApp.sendEvent(try mouse(.leftMouseUp, at: drag2, in: f.window))
        f.settle()

        let expected1 = Int(f.presenter.client(drag1).x.rounded())
        let expected2 = Int(f.presenter.client(drag2).x.rounded())
        XCTAssertEqual(slotString(f, "log"), " d m(\(expected1)) m(\(expected2)) c(\(expected2))")
        XCTAssertNil(f.presenter.pointerSource)
        XCTAssertFalse(f.presenter.pointerHolds)
    }

    func testRemovedSelfHolderAndRemovedBoardClearPointerSourceAndBlockHoverUntilLift() throws {
        clicksArriveAsInTheKeyWindow()
        let page = """
        component App
          state showSelf = true
          state showBoard = true
          state selfLog = ""
          state boardLog = ""
          state peerMoves = 0
          state afterClicks = 0
          action selfDown(e: PointerEvent)
            selfLog = `${selfLog} d`
          action selfMove(e: PointerEvent)
            selfLog = `${selfLog} m`
            showSelf = false
          action selfUp(e: PointerEvent)
            selfLog = `${selfLog} u`
          action selfCancel(e: PointerEvent)
            selfLog = `${selfLog} c`
          action boardDown(e: PointerEvent)
            boardLog = `${boardLog} d`
          action boardMove(e: PointerEvent)
            boardLog = `${boardLog} m`
            showBoard = false
          action boardUp(e: PointerEvent)
            boardLog = `${boardLog} u`
          action boardCancel(e: PointerEvent)
            boardLog = `${boardLog} c`
          action peerMove(e: PointerEvent)
            peerMoves = peerMoves + 1
          action clickAfter
            afterClicks = afterClicks + 1
          view
            column gap=8 padding=8 width=400 height=280
              if showSelf
                box testId="self-card" width=120 height=50 pointerdown=selfDown pointermove=selfMove pointerup=selfUp pointercancel=selfCancel
                  text "Self" testId="self-label"
              if showBoard
                row testId="board" width=180 height=60 pointerdown=boardDown pointermove=boardMove pointerup=boardUp pointercancel=boardCancel
                  box testId="board-card" width=120 height=44
              box testId="peer" width=160 height=44 pointermove=peerMove
              box testId="after" width=120 height=36 press=clickAfter
                text "After"
        """
        let f = try SheetFixture(page: page, size: CGSize(width: 440, height: 320))
        defer { f.close() }
        f.window.orderFront(nil)
        let peer = try f.node("peer")
        let after = try f.node("after")

        // Subcase A: self-handler card removes itself on pointermove.
        let selfLabel = try f.node("self-label")
        let selfStart = center(selfLabel)
        NSApp.sendEvent(try mouse(.leftMouseDown, at: selfStart, in: f.window))
        NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: selfStart.x + 12, y: selfStart.y), in: f.window))
        f.settle()
        XCTAssertFalse(f.presenter.pointerHolds)
        XCTAssertNotNil(f.presenter.pointerSource, "source stays recorded until lift so free hover stays blocked")

        // Free hover on `peer` stays blocked while button is held.
        let peerNow = center(peer)
        peer.pointerHovered(try mouse(.mouseMoved, at: peerNow, in: f.window))
        f.presenter.flushHoverMove()
        XCTAssertEqual(slotNumber(f, "peerMoves"), 0)

        // Lifting the button clears `pointerSource` cleanly so hover and fresh clicks work again.
        NSApp.sendEvent(try mouse(.leftMouseUp, at: peerNow, in: f.window))
        f.settle()
        XCTAssertNil(f.presenter.pointerSource, "lift must clear pointerSource even when sole holder died")
        XCTAssertEqual(slotString(f, "selfLog"), " d m")

        peer.pointerHovered(try mouse(.mouseMoved, at: center(peer), in: f.window))
        f.presenter.flushHoverMove()
        XCTAssertEqual(slotNumber(f, "peerMoves"), 1, "hover resumes after lift")

        // Subcase B: ancestor board removes itself mid-drag.
        let boardCard = try f.node("board-card")
        let boardStart = center(boardCard)
        NSApp.sendEvent(try mouse(.leftMouseDown, at: boardStart, in: f.window))
        NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: boardStart.x + 12, y: boardStart.y), in: f.window))
        f.settle()
        XCTAssertFalse(f.presenter.pointerHolds)
        let afterPeer = center(peer)
        NSApp.sendEvent(try mouse(.leftMouseDragged, at: afterPeer, in: f.window))
        NSApp.sendEvent(try mouse(.leftMouseUp, at: afterPeer, in: f.window))
        f.settle()
        XCTAssertNil(f.presenter.pointerSource)
        XCTAssertEqual(slotString(f, "boardLog"), " d m")

        let afterAt = center(after)
        NSApp.sendEvent(try mouse(.leftMouseDown, at: afterAt, in: f.window))
        NSApp.sendEvent(try mouse(.leftMouseUp, at: afterAt, in: f.window))
        f.settle()
        XCTAssertEqual(slotNumber(f, "afterClicks"), 1)
    }

    func testKeyedReorderKeepsDragAndReparentCancelsPress() throws {
        clicksArriveAsInTheKeyWindow()
        let page = """
        component App
          state items = ["a", "b", "c"]
          state reordered = false
          state log = ""
          action down(k: string, e: PointerEvent)
            log = `${log} d:${k}`
          action moved(k: string, e: PointerEvent)
            log = `${log} m:${k}`
            if !reordered
              reordered = true
              items = ["c", "a", "b"]
          action up(k: string, e: PointerEvent)
            log = `${log} u:${k}`
          view
            column padding=8 width=240 height=200
              for k in items key=k
                box testId=`row-${k}` width=180 height=36 pointerdown=down(k) pointermove=moved(k) pointerup=up(k)
                  text k
        """
        let f = try SheetFixture(page: page, size: CGSize(width: 260, height: 240))
        defer { f.close() }
        f.window.orderFront(nil)
        let rowA = try f.node("row-a")
        let start = center(rowA)

        NSApp.sendEvent(try mouse(.leftMouseDown, at: start, in: f.window))
        NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: start.x + 10, y: start.y), in: f.window))
        f.settle()
        NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: start.x + 20, y: start.y), in: f.window))
        NSApp.sendEvent(try mouse(.leftMouseUp, at: NSPoint(x: start.x + 20, y: start.y), in: f.window))
        f.settle()
        XCTAssertEqual(slotString(f, "log"), " d:a m:a m:a u:a")

        // Direct reparenting of a pressed card between lists clears `pressed` while keeping board drag alive.
        let p = Presenter()
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 160), styleMask: [.titled], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        win.contentView = p.viewport
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointermove", "pointerup"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "view", "handlers": ["press"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "children", "id": 2, "ids": [4]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 160],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 150, "h": 120],
            ["op": "frame", "id": 3, "x": 160, "y": 0, "w": 150, "h": 120],
            ["op": "frame", "id": 4, "x": 10, "y": 10, "w": 100, "h": 50],
        ]))
        defer { win.close() }
        var pointerLog: [PointerKind] = [], presses: [UInt32] = []
        p.onPointer = { _, k, _ in pointerLog.append(k) }
        p.onPress = { presses.append($0) }
        let card = try XCTUnwrap(p.views[4])
        let at = center(card)
        card.mouseDown(with: try mouse(.leftMouseDown, at: at, in: win))
        XCTAssertTrue(card.pressed)
        // Reparent card #4 from list #2 into list #3.
        p.apply(wireBatch([
            ["op": "children", "id": 2, "ids": []],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 10, "y": 10, "w": 100, "h": 50],
        ]))
        XCTAssertFalse(card.pressed, "reparenting across lists clears pressed")
        let newAt = center(card)
        card.mouseDragged(with: try mouse(.leftMouseDragged, at: newAt, in: win))
        card.mouseUp(with: try mouse(.leftMouseUp, at: newAt, in: win))
        XCTAssertEqual(pointerLog, [.down, .move, .up])
        XCTAssertEqual(presses, [], "reparented card must not fire ghost press on lift")
    }

    func testDisabledInertPointerEventsNoneDisplayNoneAndStrayButtonUp() throws {
        clicksArriveAsInTheKeyWindow()

        // 1. disabled=true and inert=true on board before down block starting the drag.
        for attr in ["disabled=true", "inert=true"] {
            let page = """
            component App
              state log = ""
              action note(tag: string, e: PointerEvent)
                log = `${log} ${tag}`
              view
                row testId="board" width=260 height=100 \(attr) pointerdown=note("d") pointermove=note("m") pointerup=note("u")
                  box testId="card" width=120 height=60
            """
            let f = try SheetFixture(page: page, size: CGSize(width: 300, height: 140))
            defer { f.close() }
            f.window.orderFront(nil)
            let card = try f.node("card")
            let at = center(card)
            card.mouseDown(with: try mouse(.leftMouseDown, at: at, in: f.window))
            card.mouseDragged(with: try mouse(.leftMouseDragged, at: NSPoint(x: at.x + 15, y: at.y), in: f.window))
            card.mouseUp(with: try mouse(.leftMouseUp, at: NSPoint(x: at.x + 15, y: at.y), in: f.window))
            f.settle()
            XCTAssertEqual(slotString(f, "log"), "", attr)
        }

        // 2. disabled or inert on card mid-drag drops card press while keeping board drag alive.
        for attr in ["disabled", "inert"] {
            let page = """
            component App
              state lockCard = false
              state cardPresses = 0
              state log = ""
              action down(e: PointerEvent)
                log = `${log} d`
              action moved(e: PointerEvent)
                log = `${log} m`
                lockCard = true
              action up(e: PointerEvent)
                log = `${log} u`
              action cancel(e: PointerEvent)
                log = `${log} c`
              action pressCard
                cardPresses = cardPresses + 1
              view
                row testId="board" width=260 height=100 pointerdown=down pointermove=moved pointerup=up pointercancel=cancel
                  box testId="card" width=120 height=60 \(attr)=lockCard press=pressCard
                    text "Card"
            """
            let f = try SheetFixture(page: page, size: CGSize(width: 300, height: 140))
            defer { f.close() }
            f.window.orderFront(nil)
            let card = try f.node("card")
            let at = center(card)
            NSApp.sendEvent(try mouse(.leftMouseDown, at: at, in: f.window))
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: at.x + 4, y: at.y), in: f.window))
            f.settle()
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: at.x + 8, y: at.y), in: f.window))
            NSApp.sendEvent(try mouse(.leftMouseUp, at: NSPoint(x: at.x + 8, y: at.y), in: f.window))
            f.settle()
            XCTAssertEqual(slotString(f, "log"), " d m m u", attr)
            XCTAssertEqual(slotNumber(f, "cardPresses"), 0, attr)
        }

        // 3. inert=true on board mid-drag cancels board immediately and ignores later moves/up.
        do {
            let page = """
            component App
              state showCard = true
              state lockBoard = false
              state step = 0
              state log = ""
              action down(e: PointerEvent)
                log = `${log} d`
              action moved(e: PointerEvent)
                log = `${log} m`
                if step == 0
                  step = 1
                  showCard = false
                else if step == 1
                  step = 2
                  lockBoard = true
              action up(e: PointerEvent)
                log = `${log} u`
              action cancel(e: PointerEvent)
                log = `${log} c`
              view
                row testId="board" width=280 height=100 inert=lockBoard pointerdown=down pointermove=moved pointerup=up pointercancel=cancel
                  if showCard
                    box testId="card" width=120 height=60
                      text "Card" testId="label"
            """
            let f = try SheetFixture(page: page, size: CGSize(width: 320, height: 140))
            defer { f.close() }
            f.window.orderFront(nil)
            let label = try f.node("label")
            let at = center(label)
            NSApp.sendEvent(try mouse(.leftMouseDown, at: at, in: f.window))
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: at.x + 10, y: at.y), in: f.window))
            f.settle()
            XCTAssertEqual(slotString(f, "log"), " d m")
            // Stray rightMouseUp while detached left drag is active must NOT cancel or end the drag.
            NSApp.sendEvent(try mouse(.rightMouseUp, at: NSPoint(x: at.x + 12, y: at.y), in: f.window, button: 1))
            XCTAssertTrue(f.presenter.pointerHolds)
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: at.x + 20, y: at.y), in: f.window))
            f.settle()
            XCTAssertEqual(slotString(f, "log"), " d m m c")
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: at.x + 30, y: at.y), in: f.window))
            NSApp.sendEvent(try mouse(.leftMouseUp, at: NSPoint(x: at.x + 30, y: at.y), in: f.window))
            f.settle()
            XCTAssertEqual(slotString(f, "log"), " d m m c")
        }

        // 4. pointer-events="none" on board with pointer-events="auto" on card keeps board drag alive after card leaves.
        do {
            let page = """
            component App
              state showCard = true
              state log = ""
              action down(e: PointerEvent)
                log = `${log} d`
              action moved(e: PointerEvent)
                log = `${log} m`
                showCard = false
              action up(e: PointerEvent)
                log = `${log} u`
              action cancel(e: PointerEvent)
                log = `${log} c`
              view
                row testId="board" width=280 height=100 pointer-events="none" pointerdown=down pointermove=moved pointerup=up pointercancel=cancel
                  if showCard
                    box testId="card" width=120 height=60 pointer-events="auto"
                      text "Card" testId="label"
            """
            let f = try SheetFixture(page: page, size: CGSize(width: 320, height: 140))
            defer { f.close() }
            f.window.orderFront(nil)
            let label = try f.node("label")
            let at = center(label)
            NSApp.sendEvent(try mouse(.leftMouseDown, at: at, in: f.window))
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: at.x + 15, y: at.y), in: f.window))
            f.settle()
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: at.x + 30, y: at.y), in: f.window))
            NSApp.sendEvent(try mouse(.leftMouseUp, at: NSPoint(x: at.x + 30, y: at.y), in: f.window))
            f.settle()
            XCTAssertEqual(slotString(f, "log"), " d m m u")
        }

        // 5. display="none" on inner board mid-drag stops inner board while outer visible holder still hears pointerup.
        do {
            let page = """
            component App
              state hideBoard = false
              state log = ""
              action note(tag: string, e: PointerEvent)
                log = `${log} ${tag}`
              action boardMove(e: PointerEvent)
                log = `${log} bm`
                hideBoard = true
              view
                column testId="outer" width=360 height=200 pointerdown=note("od") pointerup=note("ou") pointercancel=note("oc")
                  row testId="board" width=280 height=100 display=(hideBoard ? "none" : "flex") pointerdown=note("bd") pointermove=boardMove pointerup=note("bu") pointercancel=note("bc")
                    box testId="card" width=120 height=60
            """
            let f = try SheetFixture(page: page, size: CGSize(width: 380, height: 240))
            defer { f.close() }
            f.window.orderFront(nil)
            let card = try f.node("card")
            let at = center(card)
            NSApp.sendEvent(try mouse(.leftMouseDown, at: at, in: f.window))
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: at.x + 10, y: at.y), in: f.window))
            f.settle()
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: at.x + 25, y: at.y), in: f.window))
            NSApp.sendEvent(try mouse(.leftMouseUp, at: NSPoint(x: at.x + 25, y: at.y), in: f.window))
            f.settle()
            XCTAssertEqual(slotString(f, "log"), " bd od bm ou")
        }
    }

    func testBegunPanRemovalAndInertCancelSurvivingHolderAndLiftPreservesUp() throws {
        clicksArriveAsInTheKeyWindow()
        let page = """
        component App
          state mode = "remove"
          state retired = false
          state panInert = false
          state log = ""
          action note(tag: string, e: PointerEvent)
            log = `${log} ${tag}`
          action onPan(dx: number, dy: number)
            log = `${log} pan`
            if mode == "remove"
              retired = true
            else if mode == "inert"
              panInert = true
          action onRelease(vx: number, vy: number)
            log = `${log} rel(${vx},${vy})`
          action onUp(e: PointerEvent)
            log = `${log} card-up`
            if mode == "lift"
              retired = true
          action setMode(m: string)
            mode = m
            retired = false
            panInert = false
            log = ""
          view
            column gap=8 padding=8 width=360 height=220
              box testId="host" width=280 height=90 pointerdown=note("d") pointerup=note("u") pointercancel=note("c")
                if !retired
                  box testId="pan-card" width=200 height=60 inert=panInert pan=onPan panrelease=onRelease pointerup=onUp
                    text "Pan" testId="pan-label"
              row gap=8
                button "MRemove" testId="m-remove" press=setMode("remove") width=80 height=28
                button "MInert" testId="m-inert" press=setMode("inert") width=80 height=28
                button "MLift" testId="m-lift" press=setMode("lift") width=80 height=28
        """
        let f = try SheetFixture(page: page, size: CGSize(width: 400, height: 260))
        defer { f.close() }
        f.window.orderFront(nil)

        // Mode 1: begun pan removed on pan -> surviving host hears pointercancel, no panrelease on removed node, no pointerup.
        do {
            let label = try f.node("pan-label")
            let at = center(label)
            NSApp.sendEvent(try mouse(.leftMouseDown, at: at, in: f.window, timestamp: 1.0))
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: at.x + 30, y: at.y), in: f.window, timestamp: 1.02))
            f.settle()
            NSApp.sendEvent(try mouse(.leftMouseUp, at: NSPoint(x: at.x + 30, y: at.y), in: f.window, timestamp: 1.04))
            f.settle()
            XCTAssertEqual(slotString(f, "log"), " d pan c")
        }

        // Mode 2: begun pan becomes inert on pan -> surviving host hears pointercancel BEFORE panrelease(0,0).
        do {
            try f.press("m-inert")
            let label = try f.node("pan-label")
            let at = center(label)
            NSApp.sendEvent(try mouse(.leftMouseDown, at: at, in: f.window, timestamp: 2.0))
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: at.x + 30, y: at.y), in: f.window, timestamp: 2.02))
            f.settle()
            NSApp.sendEvent(try mouse(.leftMouseUp, at: NSPoint(x: at.x + 30, y: at.y), in: f.window, timestamp: 2.04))
            f.settle()
            XCTAssertEqual(slotString(f, "log"), " d pan c rel(0,0)")
        }

        // Mode 3: begun pan removed during pointerup at lift -> host hears pointerup and ZERO pointercancel.
        do {
            try f.press("m-lift")
            let label = try f.node("pan-label")
            let at = center(label)
            NSApp.sendEvent(try mouse(.leftMouseDown, at: at, in: f.window, timestamp: 3.0))
            NSApp.sendEvent(try mouse(.leftMouseDragged, at: NSPoint(x: at.x + 30, y: at.y), in: f.window, timestamp: 3.02))
            f.settle()
            NSApp.sendEvent(try mouse(.leftMouseUp, at: NSPoint(x: at.x + 30, y: at.y), in: f.window, timestamp: 3.04))
            f.settle()
            XCTAssertEqual(slotString(f, "log"), " d pan card-up u")
        }
    }
}
#endif
