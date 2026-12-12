#if os(macOS)
import AppKit
import XCTest
@testable import ExactCore
@testable import ExactKit

/// Batches reach the presenter in the order the runtime made them (LLP 1072 T13).
final class BatchOrderMacTests: XCTestCase {
    private var window: NSWindow?
    override func tearDown() { window?.close(); window = nil }

    /// A booted session showing root 9001 with boxes 9004 and 9005.
    private func session(_ label: String) throws -> ExactSession {
        let session = ExactSession(app: ExactApp.shared, label: label, launchPlace: LaunchPlace(environment: [:]))
        XCTAssertNil(session.boot(plan: try TableFixture.plan("component App\n  view\n    text \"boot\"\n"), size: CGSize(width: 400, height: 600)).error)
        _ = NSApplication.shared
        let viewport = session.presenter.viewport
        viewport.frame = NSRect(x: 0, y: 0, width: 400, height: 600)
        let window = NSWindow(contentRect: viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = viewport
        self.window = window
        session.apply(wireBatch([9001, 9004, 9005].map { ["op": "create", "id": $0, "kind": "view", "style": [String: Any]()] } + [
            ["op": "children", "id": 9001, "ids": [9004, 9005]], ["op": "roots", "ids": [9001]],
            ["op": "frame", "id": 9001, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ["op": "frame", "id": 9004, "x": 0.0, "y": 500.0, "w": 10.0, "h": 10.0], ["op": "frame", "id": 9005, "x": 20.0, "y": 500.0, "w": 10.0, "h": 10.0],
        ]))
        return session
    }
    private func reply(_ session: ExactSession, _ batch: Batch) {
        session.repliesInFlight += 1
        session.replySubmissions.append(0)
        session.publish(.reply, RuntimeCompletion(lease: session.runtime.completionLease, batch: batch))
    }
    private func notice(_ session: ExactSession, _ batch: Batch) {
        session.noticesInFlight += 1
        session.publish(.notice, RuntimeCompletion(lease: session.runtime.completionLease, batch: batch))
    }
    private func title(_ id: Int, _ value: String) -> [String: Any] { ["op": "props", "id": id, "set": ["title": value]] }

    func testBatchesApplyInTheOrderTheyWereMade() throws {
        let session = try session("batch-order")
        defer { session.destroy() }
        var order: [UInt64] = []
        func made(_ value: String) -> Batch { var b = wireBatch([title(9004, value)]); b.sequence = session.runtime.sequence.next(); return b }
        // Publications 2 and 4 wait when 3 comes.
        let two = made("2"), three = made("3"), four = made("4")
        session.onApplyForTests = { order.append($0.sequence) }
        reply(session, two)
        notice(session, four)
        session.apply(three)
        session.drainFill()
        XCTAssertEqual(order, [two, three, four].map(\.sequence))
        XCTAssertEqual(session.presenter.views[9004]?.props["title"], "4")

        // A and B published, and landing A makes C (an autofocus): C follows B.
        order = []
        let a = made("a"), b = made("b")
        var c: UInt64 = 0
        session.onApplyForTests = { batch in
            order.append(batch.sequence)
            guard batch.sequence == a.sequence else { return }
            let callback = made("c")
            c = callback.sequence
            session.apply(callback)
        }
        reply(session, a)
        reply(session, b)
        session.landPublished()
        XCTAssertEqual(order, [a.sequence, b.sequence, c])
        XCTAssertEqual(session.presenter.views[9004]?.props["title"], "c")

        // A publication the owner made before a batch reaching the presenter lands first; what landing it
        // makes, made after that batch, follows it.
        order = []
        let early = made("early"), batch = made("batch")
        session.onApplyForTests = { applied in
            order.append(applied.sequence)
            guard applied.sequence == early.sequence else { return }
            let callback = made("callback")
            c = callback.sequence
            session.apply(callback)
        }
        // Published with no turn of its own scheduled, as when a drain already claimed it.
        session.tickInFlight = true
        _ = session.published.append((.tick, RuntimeCompletion(lease: session.runtime.completionLease, batch: early)))
        session.applyNow(batch)
        XCTAssertEqual(order, [early.sequence, batch.sequence, c])
        XCTAssertEqual(session.presenter.views[9004]?.props["title"], "callback")

        // A batch made while another applies (a callback the apply runs) applies after it.
        order = []
        let outer = made("outer")
        session.onApplyForTests = { applied in
            order.append(applied.sequence)
            guard applied.sequence == outer.sequence else { return }
            let callback = made("inner")
            c = callback.sequence
            session.apply(callback)
        }
        session.apply(outer)
        XCTAssertEqual(order, [outer.sequence, c])
        XCTAssertEqual(session.presenter.views[9004]?.props["title"], "inner")
    }

    func testAnEmptyInputBehindAWaitingBatchUsesFullApplyAndItsCallbacks() throws {
        let session = try session("pending-window-state")
        defer { session.destroy() }
        var archives: [String] = []
        var presented: [String] = []
        session.windowStateDidChange = { [unowned session] in archives.append(session.windowState["tab"] ?? "") }
        session.onApplyForTests = { batch in if let tab = batch.windowState?["tab"] { presented.append(tab) } }
        var first = wireBatch([])
        first.windowState = ["tab": "A"]
        first.sequence = session.runtime.sequence.next()
        session.wait(PendingBatch(batch: first))
        var later = wireBatch([])
        later.windowState = ["tab": "B"]
        let applied = session.appliedBatches
        session.applyAppKitEvent(later)
        XCTAssertEqual(session.appliedBatches, applied + 2)
        XCTAssertEqual(archives, ["A", "B"])
        XCTAssertEqual(session.windowState, ["tab": "B"])
        XCTAssertEqual(presented, ["A", "B"])
    }

    func testAHandlersEventResultsComeBackAtOnceThoughItsBatchWaits() throws {
        let session = try session("event-results")
        defer { session.destroy() }
        let prevent = wireBatch([["op": "command", "name": "preventDefault", "args": [Any]()], ["op": "command", "name": "stopPropagation", "args": [Any]()],
                                 title(9004, "key")])
        // A key's batch made while another applies waits for it; the dispatch reads its results as it returns.
        var during: (prevented: Bool, stopped: Bool, title: String?)?
        session.onApplyForTests = { _ in
            session.onApplyForTests = nil
            session.presenter.defaultPrevented = false; session.presenter.propagationStopped = false
            session.apply(prevent)
            during = (session.presenter.defaultPrevented, session.presenter.propagationStopped, session.presenter.views[9004]?.props["title"])
        }
        session.apply(wireBatch([title(9005, "outer")]))
        XCTAssertEqual(during?.prevented, true)
        XCTAssertEqual(during?.stopped, true)
        XCTAssertNil(during?.title, "its batch waited")
        XCTAssertEqual(session.presenter.views[9004]?.props["title"], "key")
    }

    func testADisplayFramesTickAndASynchronousAdvanceWaitAsTheirKind() throws {
        let session = try session("clock-kinds")
        defer { session.destroy() }
        // Made while a batch applies, each waits for it: as a tick and an advance.
        var kinds: [(tick: Bool, advance: Bool)] = []
        session.onApplyForTests = { _ in
            session.onApplyForTests = nil
            _ = session.frames.submitMotionTick(now: session.now(), frame: nil)
            kinds.append((session.waits(.tick), session.waits(.advance)))
            session.timerDue = 0
            session.advanceIfDue()
            kinds.append((session.waits(.tick), session.waits(.advance)))
        }
        session.apply(wireBatch([title(9004, "outer")]))
        XCTAssertEqual(kinds.map(\.tick), [true, true])
        XCTAssertEqual(kinds.map(\.advance), [false, true])
        XCTAssertTrue(session.pending.isEmpty, "both applied after it")
    }

    func testAButtonShowsTheFaceItsBatchCarries() throws {
        let session = try session("button-face")
        defer { session.destroy() }
        func face(_ title: String) -> ControlRead { ControlRead(face: Data(#"{"button":true,"title":"\#(title)"}"#.utf8)) }
        var made = wireBatch([["op": "create", "id": 9010, "kind": "control", "props": ["type": "button"], "handlers": ["press"]],
                              ["op": "children", "id": 9001, "ids": [9004, 9005, 9010]],
                              ["op": "frame", "id": 9010, "x": 0.0, "y": 540.0, "w": 120.0, "h": 32.0]])
        made.controlReads = [9010: face("made")]
        // The runtime's face has moved on since the batch was made: a read of it would show this.
        var live = ButtonFace(); live.title = "live"
        session.presenter.buttonFace = { _ in live }
        session.apply(made)
        let button = try XCTUnwrap(session.presenter.controls.controls[9010] as? NativeButtonMac)
        XCTAssertEqual(button.title, "made")
        // A batch that changes no face carries none, and the button keeps the last one applied.
        var frame = wireBatch([["op": "frame", "id": 9010, "x": 0.0, "y": 541.0, "w": 120.0, "h": 32.0]])
        frame.controlReads = [:]
        session.apply(frame)
        XCTAssertEqual(button.title, "made")
        var pressed = wireBatch([])
        pressed.controlReads = [9010: face("pressed")]
        session.apply(pressed)
        XCTAssertEqual(button.title, "pressed")
    }

    func testABatchTheRuntimeMakesCarriesTheStateOfTheControlsItMakes() throws {
        let session = ExactSession(app: ExactApp.shared, label: "controls-read", launchPlace: LaunchPlace(environment: [:]))
        defer { session.destroy() }
        let source = """
        component App
          view
            column
              button
                text "Hi"
              select value="b" aria-label="Pick"
                option "A" value="a"
                option "B" value="b"
              input type="radio" name="g" value="x" aria-label="X"
              input type="radio" name="g" value="y" aria-label="Y"

        """
        let boot = session.boot(plan: try TableFixture.plan(source), size: CGSize(width: 400, height: 600))
        XCTAssertNil(boot.error)
        let reads = try XCTUnwrap(boot.controlReads).values
        XCTAssertEqual(reads.compactMap(\.face).map { ButtonFace(json: $0).title }, ["Hi"])
        XCTAssertEqual(reads.compactMap(\.select).map { SelectMenu(json: $0) }, [SelectMenu(options: [.init(value: "a", label: "A", disabled: false), .init(value: "b", label: "B", disabled: false)], chosen: 1)])
        XCTAssertEqual(reads.compactMap(\.radio).map { RadioGroup(json: $0).group.count }, [2, 2])
    }
}
#endif
