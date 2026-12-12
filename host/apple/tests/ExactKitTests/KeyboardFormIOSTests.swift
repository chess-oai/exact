#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactCollections
@testable import ExactGroupedLists

/// Keyboard avoidance and Next-field navigation in native grouped lists
/// (LLP 1116.003 D2), including pinned controls (LLP 1116.008 D8), and the
/// caret of a text area that grows as it is typed into.
final class KeyboardFormIOSTests: XCTestCase {
    private var window: UIWindow?
    private var session: ExactSession?
    /// Model a number pad occupying the bottom 302 points of this window.
    private var keys: CGFloat { (window?.bounds.height ?? 0) - 302 }

    override func tearDown() {
        session?.destroy()
        session = nil
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    private func waitFor(_ what: String, file: StaticString = #filePath, line: UInt = #line, _ ready: () -> Bool) {
        func done() -> Bool {
            guard let session, !Agent(session: session).nativeInFlight() else { return false }
            return ready()
        }
        let deadline = Date().addingTimeInterval(10)
        while !done(), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05)) }
        XCTAssertTrue(done(), what, file: file, line: line)
    }

    private func named(_ id: String) -> NodeView? { session?.presenter.views.values.first { $0.props["testId"] == id } }

    private func fieldsShown(_ fields: [NodeView], below top: CGFloat) -> Bool {
        fields.allSatisfy { v in
            v.window != nil && box(v).maxY <= keys + 0.5 && box(v).minY >= top - 0.5
                && hit(atCenterOf: v)?.isDescendant(of: v) == true
        }
    }

    private func safeAreaBottom(_ p: Presenter) -> CGFloat? {
        guard let view = p.navigationHost.activeRoute?.view else { return nil }
        return view.convert(view.safeAreaLayoutGuide.layoutFrame, to: nil).maxY
    }

    private func pinnedLayoutReady(_ p: Presenter) -> Bool {
        guard let bar = named("pinned-bar"), let memo = named("pinned-memo"), let node = named("pinned-scroll"),
              let scroll = p.navigationHost.shownScroll(node), let bottom = safeAreaBottom(p), let window else { return false }
        return bar.window != nil && memo.window != nil && abs(box(bar).maxY - bottom) < 0.5
            && abs(box(scroll).maxY - window.bounds.maxY) < 0.5
            && abs(scroll.adjustedContentInset.bottom - window.bounds.maxY + bottom) < 0.5
    }

    private func fixture(_ plan: String = "EXACT_KEYBOARD_PLAN") throws -> ExactSession {
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment[plan], "build.mjs --test --ios compiles \(plan)")
        ExactGroupedLists.install()
        let session = ExactApp.shared.makeSession(label: "keyboard-form")
        self.session = session
        let view = ExactView(session: session)
        let host = UIViewController()
        let scene = hostedWindowScene()
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: .zero)
        window.frame = window.screen.bounds
        window.rootViewController = host
        window.makeKeyAndVisible()
        view.frame = host.view.bounds
        view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        host.view.addSubview(view)
        self.window = window
        XCTAssertNil(session.boot(plan: try Data(contentsOf: URL(fileURLWithPath: path)), size: view.bounds.size).error)
        view.layoutIfNeeded()
        waitFor("the initial field is laid out") {
            let field = self.named(plan == "EXACT_KEYBOARD_PLAN" ? "reps" : "note")
            return field?.window != nil && (field?.bounds.width ?? 0) > 0
        }
        return session
    }

    private func node(_ testId: String) throws -> NodeView {
        try XCTUnwrap(session?.presenter.views.values.first { $0.props["testId"] == testId }, "no \(testId)")
    }

    /// A view's frame in the window; a node's laid-out box, which reach draws past (LLP 1123 D13)
    private func box(_ v: UIView) -> CGRect { v.convert((v as? NodeView)?.laidOutBox ?? v.bounds, to: nil) }

    /// The grouped list's cell a field's row is carried in, in the window: what UIKit's list shows of a focused row.
    private func cellBox(_ field: NodeView, file: StaticString = #filePath, line: UInt = #line) throws -> CGRect {
        box(try XCTUnwrap(sequence(first: field as UIView, next: \.superview).first { $0 is UICollectionViewCell },
                          "\(field.props["testId"] ?? "the field") is carried in a cell", file: file, line: line))
    }

    /// Whether a field's row, its whole cell, ends above `top`.
    private func rowShown(_ field: NodeView, above top: CGFloat) -> Bool { (try? cellBox(field).maxY <= top + 0.5) == true }

    private func hit(atCenterOf view: UIView) -> UIView? {
        let center = CGPoint(x: view.bounds.midX, y: view.bounds.midY)
        return window?.hitTest(view.convert(center, to: window), with: nil)
    }

    /// Focuses `node`'s field with the keyboard modeled as put away, which
    /// reports no first responder until the test raises it. Once an earlier
    /// test has loaded the keyboard, UIKit brings a real one up as soon as a
    /// field is focused, and without the model the presenter would reveal the
    /// field above those keys before the test raises its own.
    private func focus(_ node: NodeView, in p: Presenter, file: StaticString = #filePath, line: UInt = #line) throws {
        setKeyboard(p, top: nil)
        XCTAssertTrue(try XCTUnwrap(node.field).becomeFirstResponder(), file: file, line: line)
    }

    private func assertReachable(_ testId: String, below bar: CGFloat, file: StaticString = #filePath, line: UInt = #line) throws {
        let v = try node(testId), r = box(v)
        XCTAssertLessThanOrEqual(r.maxY, keys + 0.5, "\(testId) above the keys: \(r)", file: file, line: line)
        XCTAssertGreaterThanOrEqual(r.minY, bar - 0.5, "\(testId) below the bar: \(r)", file: file, line: line)
        let hit = hit(atCenterOf: v)
        XCTAssertTrue(hit?.isDescendant(of: v) == true, "\(testId) takes a touch at its middle, not \(String(describing: hit))", file: file, line: line)
    }


    /// A focused field's row stays above the keys in a tab's grouped list, a covered one moving by the least that
    /// shows its cell, flush with the keys, and the rest of its section stays under them, as in UIKit's list and
    /// SwiftUI's `Form`.
    func testAFocusedFieldsRowStaysAboveTheKeyboardInATabsGroupedList() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let session = try fixture()
        let p = session.presenter
        let tabs = try XCTUnwrap(p.navigationHost.tabController, "the tabs are a UITabBarController")
        let nav = try XCTUnwrap(tabs.selectedViewController as? UINavigationController)
        let reps = try node("reps"), add = try node("add-set")
        XCTAssertFalse(p.views.values.contains { $0.field?.isFirstResponder == true }, "mounting the workout form does not summon a keyboard")
        XCTAssertEqual(reps.field?.keyboardType, .numberPad)
        XCTAssertEqual(try node("weight").field?.keyboardType, .decimalPad)
        XCTAssertGreaterThan(box(add).minY, keys, "the fixture's Add button starts where the keys will be")
        let resting = box(tabs.tabBar)
        try focus(reps, in: p)
        setKeyboard(p, top: keys)
        let bar = box(nav.navigationBar).maxY
        let route = try XCTUnwrap(nav.topViewController as? RouteController)
        // The route's content root ends at the keys' top (LLP 1123 D3, D7)
        waitFor("the field's row clears the accessory") {
            abs(self.box(route.node).maxY - self.keys) < 0.5
                && self.fieldsShown([reps], below: bar) && self.rowShown(reps, above: self.keys)
        }
        try assertReachable("reps", below: bar)
        XCTAssertGreaterThan(box(add).minY, keys - 0.5, "Add Set stays under the keys, as the rest of a section does: \(box(add))")
        _ = try XCTUnwrap(reps.field?.inputAccessoryView)
        XCTAssertEqual(box(p.viewport), try XCTUnwrap(window).bounds, "the native container remains full-size under the keyboard and accessory")
        XCTAssertEqual(box(tabs.tabBar).minY, resting.minY, accuracy: 0.5, "the native tab bar keeps its position: \(box(tabs.tabBar))")

        let field = try XCTUnwrap(reps.field)
        XCTAssertTrue(field.isFirstResponder, "the field keeps focus while the keyboard changes its viewport")
        _ = reps.textFieldShouldReturn(field)
        let weight = try node("weight")
        waitFor("Next focuses and reveals Weight") {
            weight.field?.isFirstResponder == true && self.fieldsShown([weight], below: bar)
                && self.rowShown(weight, above: self.keys)
        }
        XCTAssertEqual(weight.field?.isFirstResponder, true, "Next moved to Weight")
        try assertReachable("weight", below: bar)
        let bench = try node("bench-reps")
        // `layout form-list native 8`, retained if the test fails.
        let hierarchy = Agent(session: session).nativeSubviews(try node("form-list").id, depth: 8, limit: 200, plan: false)
        let data = try JSONSerialization.data(withJSONObject: hierarchy, options: [.prettyPrinted, .sortedKeys])
        let attachment = XCTAttachment(data: data, uniformTypeIdentifier: "public.json")
        attachment.name = "Native form-list hierarchy before Next"
        self.add(attachment)
        XCTAssertNotNil(bench.window, "the clipped field is still mounted")
        XCTAssertFalse(bench.bounds.isEmpty, "the offscreen field has laid-out bounds")
        // The list reaches under the keys (LLP 1123 D13), whose own window takes a touch there
        XCTAssertGreaterThanOrEqual(box(bench).minY, keys,
                                    "the next field starts below the accessory, so Next must reveal it")
        _ = weight.textFieldShouldReturn(try XCTUnwrap(weight.field))
        waitFor("Next reveals the next section's field") {
            bench.field?.isFirstResponder == true && self.fieldsShown([bench], below: bar)
                && self.rowShown(bench, above: self.keys)
        }
        XCTAssertEqual(bench.field?.isFirstResponder, true, "Next moved on to the next section's field")
        try assertReachable("bench-reps", below: bar)
        let row = try cellBox(bench)
        XCTAssertEqual(row.maxY, keys, accuracy: 0.5, "by the least, the row's whole cell flush with the keys, as UIKit's list shows it: \(row)")
        bench.field?.resignFirstResponder()
        setKeyboard(p, top: nil)
        waitFor("the tab bar returns after the keyboard") {
            p.keyboardTop == nil && abs(self.box(tabs.tabBar).minY - resting.minY) < 0.5
        }
        XCTAssertEqual(box(tabs.tabBar).minY, resting.minY, accuracy: 0.5, "the tab bar where it was before the keys")
    }

    /// A field the keys leave in view takes focus and the page stays still, as in UIKit's tables and lists and
    /// SwiftUI's forms and scroll views, here in a page column taller than the space above the keys, as the Landmarks
    /// collection editor's is (LLP 1116.003 D2.1): Title as the keys rise, then Description with them up, the Title
    /// heading in view throughout, then Notes, whose bottom is 3 points above the keys, closer than Exact's air.
    func testAFieldTheKeysLeaveInViewTakesFocusAndThePageStaysStill() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let session = try fixture()
        let p = session.presenter
        _ = Agent(session: session).tap(["id": Int(try node("tab-editor").id)])
        let heading = try node("editor-title-heading"), title = try node("editor-title"), description = try node("editor-description")
        let notes = try node("editor-notes")
        waitFor("the editor tab is laid out") { notes.window != nil && notes.bounds.height > 0 }
        let headed = box(heading), titled = box(title), described = box(description), noted = box(notes)
        // Keys just under Notes, wherever the screen's height puts the fixture's own
        let top = noted.maxY + 3
        title.textFieldDidBeginEditing(try XCTUnwrap(title.field))
        setKeyboard(p, top: top)
        waitFor("the keys are up") { p.keyboardTop != nil }
        XCTAssertEqual(box(title).minY, titled.minY, accuracy: 0.5, "Title stays where it was: \(box(title)), keys at \(top)")
        XCTAssertEqual(box(heading).minY, headed.minY, accuracy: 0.5, "and its heading with it: \(box(heading))")
        description.textViewDidBeginEditing(try XCTUnwrap(description.textArea))
        setKeyboard(p, top: top)
        waitFor("the keys stay up") { p.keyboardTop != nil }
        XCTAssertEqual(box(description).minY, described.minY, accuracy: 0.5, "Description stays where it was: \(box(description))")
        XCTAssertEqual(box(heading).minY, headed.minY, accuracy: 0.5, "the Title heading still shows above it: \(box(heading))")
        notes.textFieldDidBeginEditing(try XCTUnwrap(notes.field))
        setKeyboard(p, top: top)
        waitFor("the keys stay up") { p.keyboardTop != nil }
        XCTAssertEqual(box(notes).minY, noted.minY, accuracy: 0.5, "Notes, 3 points above the keys, stays where it was: \(box(notes))")
    }

    /// A field the keys cover takes focus and the page moves by the least that shows it with eight points of air, not
    /// to the port's top, in a page column taller than the space above the keys (LLP 1116.003 D2.1).
    func testACoveredFieldMovesThePageByTheLeast() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let session = try fixture()
        let p = session.presenter
        _ = Agent(session: session).tap(["id": Int(try node("tab-editor").id)])
        let notes = try node("editor-notes")
        waitFor("the editor tab is laid out") { notes.window != nil && notes.bounds.height > 0 }
        // Keys whose top crosses Notes
        let top = box(notes).minY + 10
        notes.textFieldDidBeginEditing(try XCTUnwrap(notes.field))
        setKeyboard(p, top: top)
        waitFor("Notes is shown") { p.keyboardTop != nil && self.box(notes).maxY <= top }
        XCTAssertEqual(box(notes).maxY, top - 8, accuracy: 0.5, "by the least, eight points above the keys: \(box(notes)), keys at \(top)")
    }

    /// A grouped row that grows as its field is typed into stays above the keys: the edit's reveal brings the grown
    /// cell back, flush with the keys, as UIKit's list does, where a cell already wholly in view had not moved. A row
    /// taller than the port is no unit to show: its field, in the row's middle, is shown alone, between the bar and
    /// the keys (LLP 1116.003 D2.1).
    func testARowThatGrowsAsItIsTypedIntoStaysAboveTheKeys() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let session = try fixture()
        let p = session.presenter
        let nav = try XCTUnwrap(p.navigationHost.tabController?.selectedViewController as? UINavigationController)
        let reps = try node("reps"), field = try XCTUnwrap(reps.field)
        let rested = try cellBox(reps)
        // Keys whose top is the row's foot: its cell wholly in view, flush with them
        let top = rested.maxY
        try focus(reps, in: p)
        setKeyboard(p, top: top)
        waitFor("the keys are up") { p.keyboardTop != nil }
        let still = try cellBox(reps)
        XCTAssertEqual(still.minY, rested.minY, accuracy: 0.5, "a cell wholly in view does not move: \(still)")
        field.insertText("8")
        reps.fieldChanged()
        waitFor("the row grows its hint and comes back above the keys") {
            (try? self.cellBox(reps).height) ?? 0 > rested.height + 10 && self.rowShown(reps, above: top)
        }
        let grown = try cellBox(reps)
        XCTAssertGreaterThan(grown.height, rested.height + 10, "typing grew the row: \(grown) from \(rested)")
        XCTAssertEqual(grown.maxY, top, accuracy: 0.5, "the grown cell flush with the keys: \(grown), keys at \(top)")
        // Keys so high that the port holds the field and its air but not the grown row: neither the row's top nor
        // its foot at the port's edge would show the field in its middle
        let bar = box(nav.navigationBar).maxY, high = bar + box(reps).height + 18
        setKeyboard(p, top: high)
        // As the keys move: a field the reveal hid came back only a moment later, a jump
        XCTAssertGreaterThanOrEqual(box(reps).minY, bar - 0.5, "the field below the bar as the keys move: \(box(reps)), bar at \(bar)")
        XCTAssertLessThanOrEqual(box(reps).maxY, high + 0.5, "and above the keys: \(box(reps)), keys at \(high)")
    }

    /// A hatch focus request reveals a field whose row has no cell and moves
    /// editing to it. Refused targets leave focus and the list's offset unchanged.
    func testProgrammaticFocusRevealsAnOffscreenGroupedFieldWithTheKeyboardUp() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "programmatic keyboard focus requires the hosted app responder chain")
        }
        let session = try fixture()
        let p = session.presenter
        let reps = try node("reps")
        let target = try node("deadlift-reps")
        let route = try XCTUnwrap(p.navigationHost.activeRoute)
        let nav = try XCTUnwrap(route.navigationController)
        let list = try XCTUnwrap(p.navigationHost.shownScroll(try node("form-list")))
        try focus(reps, in: p)
        setKeyboard(p, top: keys)
        waitFor("the initial field clears the keyboard") {
            self.fieldsShown([reps], below: self.box(nav.navigationBar).maxY)
        }
        XCTAssertFalse(sequence(first: target as UIView, next: \.superview).contains { $0 is UICollectionViewCell },
                       "the target starts in a virtualized row with no native cell")
        let before = list.contentOffset.y

        func assertRefused(_ target: NodeView, reason: String, file: StaticString = #filePath, line: UInt = #line) throws {
            p.focusNode(target)
            let reply = try JSONSerialization.jsonObject(with: Data(session.agent("{\"op\":\"logs\"}").utf8)) as? [String: Any]
            let lines = try XCTUnwrap(reply?["lines"] as? [String], "the session exposes its focus journal", file: file, line: line)
            XCTAssertTrue(lines.last?.hasSuffix("refused: \(reason)") == true,
                          "focus refusal reports \(reason): \(lines)", file: file, line: line)
            XCTAssertTrue(reps.field?.isFirstResponder == true, "a refused focus leaves the current editor focused", file: file, line: line)
            XCTAssertEqual(list.contentOffset.y, before, accuracy: 0.5, "a refused focus does not scroll the list", file: file, line: line)
        }

        let button = try node("add-exercise")
        XCTAssertTrue(p.groupedLists?.draws(button.id) == true, "UIKit draws this row instead of carrying its authored button")
        try assertRefused(button, reason: "hidden ancestor")
        for (property, reason) in [("disabled", "disabled"), ("inert", "inert ancestor")] {
            target.props[property] = "true"
            try assertRefused(target, reason: reason)
            target.props[property] = nil
        }
        let section = try XCTUnwrap(sequence(first: target as UIView, next: \.superview)
            .compactMap { $0 as? NodeView }.first { p.groupedLists?.hidSection($0) == true })
        let style = section.style
        section.style["display"] = .string("none")
        try assertRefused(target, reason: "hidden ancestor")
        section.style = style

        p.focusNode(target)

        waitFor("programmatic focus mounts and reveals the target row") {
            target.field?.isFirstResponder == true && self.fieldsShown([target], below: self.box(nav.navigationBar).maxY)
                && self.rowShown(target, above: self.keys)
        }
        XCTAssertGreaterThan(list.contentOffset.y, before, "the native list scrolls to the requested field")
        try assertReachable("deadlift-reps", below: box(nav.navigationBar).maxY)
        XCTAssertEqual(p.viewport.contentOffset.y, 0, accuracy: 0.5, "the document viewport does not scroll; the list does")
    }

    func testTheBarFollowsAGroupedListThatReplacesTheRoutesScrollInPlace() throws {
        let session = try fixture()
        let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
        _ = Agent(session: session).tap(["id": Int(try node("tab-other").id)])
        waitFor("the Other tab mounts its route") {
            (tabs.selectedViewController as? UINavigationController)?.topViewController?.navigationItem.title == "Other"
                && self.named("fill")?.window != nil
        }
        let nav = try XCTUnwrap(tabs.selectedViewController as? UINavigationController)
        let route = try XCTUnwrap(nav.topViewController)
        XCTAssertEqual(route.navigationItem.title, "Other")
        XCTAssertEqual(route.navigationItem.largeTitleDisplayMode, .always)
        XCTAssertTrue(route.contentScrollView(for: .top) is ScrollView, "the empty state's scroll")
        _ = Agent(session: session).tap(["id": Int(try node("fill").id)])
        waitFor("the grouped list replaces the empty scroll") {
            guard let list = self.named("other-list"), list.window != nil else { return false }
            return session.presenter.navigationHost.shownScroll(list) is GroupedScroller
        }
        XCTAssertNotNil(try? node("other-list"), "the list took the scroll's place")
        for edge: NSDirectionalRectEdge in [.top, .bottom] {
            let shown = route.contentScrollView(for: edge)
            XCTAssertTrue(shown is GroupedScroller, "edge \(edge.rawValue) follows the list's collection view, not \(String(describing: shown))")
        }
    }

    /// The room a field at the end takes above a bar pinned over its scroller is a held term of
    /// D14's writer while the keys are up, driven by D14's kernel pinned depth, replaced by each reveal and given back
    /// when the keys go (LLP 1116.008 D8; LLP 1123 D7, D14). The bar is measured by its laid-out box, which its
    /// background reaches past to the screen's edge (D13).
    func testAFieldAtTheEndIsShownAboveABarPinnedOverItsScroller() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let session = try fixture()
        let p = session.presenter
        _ = Agent(session: session).tap(["id": Int(try node("tab-pinned").id)])
        let author = try node("pinned-author"), memo = try node("pinned-memo"), bar = try node("pinned-bar"), list = try node("pinned-scroll")
        let scroll = try XCTUnwrap(list.scrollView as? ScrollView)
        waitFor("the pinned tab is written") { memo.window != nil && bar.window != nil && scroll.writtenWhole }
        let base = scroll.contentInset.bottom
        let cover = { bar.convert(bar.laidOutBox, to: nil) }
        memo.textFieldDidBeginEditing(try XCTUnwrap(memo.field))
        setKeyboard(p, top: keys)
        waitFor("Memo clears the pinned bar") { self.box(memo).maxY <= cover().minY + 0.5 && scroll.contentInset.bottom > base }
        let room = list.extras?.pinnedRoom ?? 0
        XCTAssertGreaterThan(list.extras?.scrollTerms?.pinnedDepth ?? 0, 0, "the kernel publishes pinnedDepth")
        XCTAssertGreaterThan(room, 0, "the writer holds the room")
        let indicator = scroll.verticalScrollIndicatorInsets.bottom
        XCTAssertTrue(hit(atCenterOf: memo)?.isDescendant(of: memo) == true, "memo takes a touch at its middle")
        p.reveal(memo)
        XCTAssertEqual(list.extras?.pinnedRoom ?? 0, room, accuracy: 0.5, "repeated reveal keeps the exact room")
        author.textFieldDidBeginEditing(try XCTUnwrap(author.field))
        setKeyboard(p, top: keys)
        waitFor("Author clears the pinned bar with less room than Memo") {
            self.box(author).maxY <= cover().minY + 0.5 && (list.extras?.pinnedRoom ?? room) < room - 5
        }
        XCTAssertLessThan(list.extras?.pinnedRoom ?? room, room - 5, "replacing the reveal shrinks held room")
        XCTAssertEqual(scroll.verticalScrollIndicatorInsets.bottom, indicator, accuracy: 0.5, "held room is content-only: the indicator keeps its place")
        memo.textFieldDidBeginEditing(try XCTUnwrap(memo.field))
        setKeyboard(p, top: keys)
        waitFor("Memo regains its room") {
            self.box(memo).maxY <= cover().minY + 0.5 && abs((list.extras?.pinnedRoom ?? 0) - room) < 0.5
        }
        memo.field?.resignFirstResponder()
        setKeyboard(p, top: nil)
        waitFor("the room goes with the keys") { list.extras?.pinnedRoom == 0 }
    }

    /// Under D14's writer, reveal uses the kernel's `pinnedDepth` without walking sibling views, computes exact
    /// content-only room from the clamped base start and raw base upper bound (including short content whose raw upper
    /// bound lies below its top inset), replaces or releases room across reveals and scrollers, and grants no extra
    /// range when no placement within the raised bounds can show the target (LLP 1123 D7, D14, "The writer").
    func testPinnedDepthDrivesRevealAndReplacesHeldRoom() throws {
        let p = Presenter()
        let host = UIViewController()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 400))
        window.rootViewController = host
        window.makeKeyAndVisible()
        self.window = window
        p.viewport.frame = host.view.bounds
        host.view.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll", "scroll_inset_adjustment": "never"]],
            ["op": "create", "id": 2, "kind": "view", "style": [:]],
            ["op": "create", "id": 3, "kind": "view", "style": [:]],
            ["op": "create", "id": 4, "kind": "view", "style": ["overflow_y": "scroll", "scroll_inset_adjustment": "never"]],
            ["op": "create", "id": 5, "kind": "view", "style": [:]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "roots", "ids": [1, 4]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 400],
            ["op": "content", "id": 1, "w": 320, "h": 600],
            ["op": "frame", "id": 2, "x": 0, "y": 20, "w": 320, "h": 30],
            ["op": "frame", "id": 3, "x": 0, "y": 550, "w": 320, "h": 30],
            ["op": "frame", "id": 4, "x": 0, "y": 0, "w": 320, "h": 400],
            ["op": "content", "id": 4, "w": 320, "h": 600],
            ["op": "frame", "id": 5, "x": 0, "y": 20, "w": 320, "h": 30],
        ]))
        host.view.layoutIfNeeded()
        let list1 = try XCTUnwrap(p.views[1]), early = try XCTUnwrap(p.views[2]), end = try XCTUnwrap(p.views[3])
        let list4 = try XCTUnwrap(p.views[4]), other = try XCTUnwrap(p.views[5])
        let scroll1 = try XCTUnwrap(list1.scrollView as? ScrollView)

        // Apply scrollTerms with pinnedDepth = 80 and NO sibling overlay views in the hierarchy.
        let applyDepth = { (node: NodeView, depth: CGFloat?, reservedTop: CGFloat?) in
            node.more.scrollTerms = ScrollTerms(reserved: [reservedTop, nil, nil, nil], pinnedDepth: depth)
            node.writeTerms()
        }
        applyDepth(list1, 80, nil)
        applyDepth(list4, 0, nil)
        XCTAssertTrue(scroll1.writerHolds)

        // Keyboard up: revealing end (550..580, +8 air = 588) in 400 - 80 = 320 visible height needs offset 268 -> room 68.
        p.keyboardTop = 300
        let basePortHeight = list1.scrollPort(scroll1).height
        p.reveal(end)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 68, accuracy: 0.5)
        XCTAssertEqual(scroll1.contentOffset.y, 268, accuracy: 0.5)
        XCTAssertEqual(scroll1.verticalScrollIndicatorInsets.bottom, 0, accuracy: 0.5, "held room moves content only")
        XCTAssertEqual(list1.scrollPort(scroll1).height, basePortHeight, accuracy: 0.5, "held room does not shrink the scrollport")

        // Repeated reveal is idempotent (no room accumulation).
        p.reveal(end)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 68, accuracy: 0.5)
        XCTAssertEqual(scroll1.contentOffset.y, 268, accuracy: 0.5)

        // Revealing an earlier field in the same scroller replaces room with 0.
        p.reveal(early)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 0, accuracy: 0.5)

        // Re-acquiring room and moving focus to another scroller releases list1's held room.
        p.reveal(end)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 68, accuracy: 0.5)
        p.reveal(other)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 0, accuracy: 0.5)

        // Short content example (LLP 1123 "The writer"): minY = -20, rawMaxY = 360 - 400 = -40,
        // start clamped to -20, visible = [0, 310] under top=20 + pinnedDepth=70, field 290..312 (+8 = 320)
        // targets offset -10 -> room = -10 - (-40) = 30.
        p.apply(wireBatch([
            ["op": "content", "id": 1, "w": 320, "h": 360],
            ["op": "frame", "id": 3, "x": 0, "y": 290, "w": 320, "h": 22],
        ]))
        applyDepth(list1, 70, 20)
        scroll1.contentSize = CGSize(width: 320, height: 360)
        scroll1.contentOffset.y = -20
        p.reveal(end)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 30, accuracy: 0.5)
        XCTAssertEqual(scroll1.contentOffset.y, -10, accuracy: 0.5)

        // Impossible-fit guard: pinnedDepth leaves less height than the target -> grants no extra range.
        applyDepth(list1, 390, 0)
        p.reveal(end)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 0, accuracy: 0.5)
    }

    /// Verifies writer-held reveal edge cases and lifecycle: overlapping insets, negative authored bottom insets with
    /// `pinnedDepth == 0`, bottom border padding edge, `scrollTerms` withdrawal and backend swap cleanup, `pinnedDepth == nil`
    /// fixed/scaled fallback vs horizontal-only scrollers, and `CollectionHost` port invariance under held room
    /// (LLP 1123 D7, D14, "The writer").
    func testWriterHeldPinnedDepthEdgeCasesAndLifecycle() throws {
        let p = Presenter()
        let host = UIViewController()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 400))
        window.rootViewController = host
        window.makeKeyAndVisible()
        self.window = window
        p.viewport.frame = host.view.bounds
        host.view.addSubview(p.viewport)
        host.view.addSubview(p.fixedOverlay.viewportHolder)
        p.fixedOverlay.viewportHolder.frame = host.view.bounds

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll", "scroll_inset_adjustment": "never"]],
            ["op": "create", "id": 2, "kind": "input", "style": [:]],
            ["op": "create", "id": 6, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden", "scroll_inset_adjustment": "never"]],
            ["op": "create", "id": 7, "kind": "view", "style": [:]],
            ["op": "create", "id": 8, "kind": "view", "style": ["position_type": "fixed", "background_color": "#222222"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 6, "ids": [7]],
            ["op": "roots", "ids": [1, 6, 8]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 400],
            ["op": "content", "id": 1, "w": 320, "h": 600],
            ["op": "frame", "id": 2, "x": 0, "y": 550, "w": 320, "h": 30],
            ["op": "frame", "id": 6, "x": 0, "y": 0, "w": 320, "h": 400],
            ["op": "content", "id": 6, "w": 600, "h": 400],
            ["op": "frame", "id": 7, "x": 0, "y": 350, "w": 320, "h": 30],
            ["op": "frame", "id": 8, "x": 0, "y": 320, "w": 320, "h": 80],
        ]))
        host.view.layoutIfNeeded()
        let list1 = try XCTUnwrap(p.views[1]), input1 = try XCTUnwrap(p.views[2])
        let horiz6 = try XCTUnwrap(p.views[6]), child7 = try XCTUnwrap(p.views[7])
        let fixedBar = try XCTUnwrap(p.views[8])
        let scroll1 = try XCTUnwrap(list1.scrollView as? ScrollView)
        let scroll6 = try XCTUnwrap(horiz6.scrollView as? ScrollView)

        let applyTerms = { (node: NodeView, reserved: [CGFloat?], depth: CGFloat?) in
            node.more.scrollTerms = ScrollTerms(reserved: reserved, pinnedDepth: depth)
            node.writeTerms()
        }

        // 1. Overlapping top+bottom insets (100 + 260 > 300) must clamp visible height to 0 (no impossible-fit bypass).
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 300]]))
        applyTerms(list1, [100, nil, 260, nil], 270)
        p.keyboardTop = 250
        p.reveal(input1)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 0, accuracy: 0.5, "overlapping insets leave no visible height")

        // Restore 320x400 frame.
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 400]]))
        applyTerms(list1, [nil, nil, nil, nil], 80)
        applyTerms(horiz6, [nil, nil, nil, nil], nil)
        XCTAssertTrue(scroll1.writerHolds)

        // 2. Negative authored bottom inset with pinnedDepth == 0 must grant no phantom room.
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["overflow_y": "scroll", "scroll_inset_adjustment": "never", "scroll_content_inset_bottom": -30]]]))
        applyTerms(list1, [nil, nil, nil, nil], 0)
        p.reveal(input1)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 0, accuracy: 0.5, "pinnedDepth 0 never overrides negative authored inset")

        // 3. Bottom border shifts the reached padding edge up by borderBottom (400 - 12 - 60 = 328 -> offset 260 -> room 60).
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["overflow_y": "scroll", "scroll_inset_adjustment": "never", "border_width_bottom": 12]]]))
        applyTerms(list1, [nil, nil, nil, nil], 60)
        scroll1.contentOffset = .zero
        p.reveal(input1)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 60, accuracy: 0.5, "pinnedDepth measures from reached padding bottom inside border")
        XCTAssertEqual(scroll1.contentOffset.y, 260, accuracy: 0.5)

        // Reset plain style with pinnedDepth = 80 -> room = 68; CollectionHost.geometry portMain stays invariant.
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["overflow_y": "scroll", "scroll_inset_adjustment": "never"]]]))
        applyTerms(list1, [nil, nil, nil, nil], 80)
        scroll1.contentOffset = .zero
        let collections = CollectionHost(p)
        let baseListPort = try XCTUnwrap(collections.geometry(1)?.portMain)
        p.reveal(input1)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 68, accuracy: 0.5)
        XCTAssertEqual(try XCTUnwrap(collections.geometry(1)?.portMain), baseListPort, accuracy: 0.5, "held room does not shrink windowed list portMain")

        // 4. `scrollTerms` withdrawal + keyboard `release()` must leave contentInset.bottom == 0 (never -68) and pinnedRoom == 0.
        list1.more.scrollTerms = nil
        list1.writeTerms()
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 0, accuracy: 0.5, "withdrawal forgets held room")
        XCTAssertEqual(scroll1.contentInset.bottom, 0, accuracy: 0.5)
        XCTAssertEqual(list1.scrollPortInsets(scroll1).bottom, 0, accuracy: 0.5)
        p.pinnedRoom.release()
        XCTAssertEqual(scroll1.contentInset.bottom, 0, accuracy: 0.5, "release after withdrawal never subtracts stale room")

        // 5. Backend swap forgets tracked room so the replacement scroll view does not inherit stale pinnedRoom,
        // and swapping a legacy (non-writer-held) scroll view restores its direct contentInset.bottom.
        applyTerms(list1, [nil, nil, nil, nil], 80)
        p.reveal(input1)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 68, accuracy: 0.5)
        let alt = UIScrollView(frame: list1.bounds)
        list1.mountNativeScrollView(alt)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 0, accuracy: 0.5, "mounting replacement scroll backend clears room")
        list1.mountNativeScrollView(nil)
        list1.writeTerms()
        let restoredScroll = try XCTUnwrap(list1.scrollView as? ScrollView)

        list1.more.scrollTerms = nil
        list1.writeTerms()
        XCTAssertFalse(restoredScroll.writerHolds)
        p.pinnedRoom.grow(restoredScroll, by: 40)
        XCTAssertEqual(restoredScroll.contentInset.bottom, 40, accuracy: 0.5)
        list1.mountNativeScrollView(alt)
        list1.mountNativeScrollView(nil)
        XCTAssertEqual(restoredScroll.contentInset.bottom, 0, accuracy: 0.5, "forgetting a legacy scroll view restores its bottom inset")
        p.writeCarriedScrolls()
        applyTerms(list1, [nil, nil, nil, nil], 80)

        // 6. `pinnedDepth == nil` fallback: horizontal-only scroller grants 0; vertical scroller detects fixed overlay
        // in `viewportHolder` and converts window depth back into scaled local coordinates.
        p.fixedOverlay.viewportHolder.addSubview(fixedBar)
        fixedBar.frame = CGRect(x: 0, y: 320, width: 320, height: 80)
        p.reveal(child7)
        XCTAssertEqual(horiz6.extras?.pinnedRoom ?? 0, 0, accuracy: 0.5, "horizontal-only scroller never takes vertical pinnedCover room")
        XCTAssertEqual(scroll6.contentInset.bottom, 0, accuracy: 0.5)

        applyTerms(list1, [nil, nil, nil, nil], nil)
        restoredScroll.contentOffset = .zero
        p.viewport.bounds = CGRect(x: 0, y: 0, width: 320, height: 400)
        p.viewport.center = CGPoint(x: 80, y: 100)
        p.viewport.transform = CGAffineTransform(scaleX: 0.5, y: 0.5)
        fixedBar.frame = CGRect(x: 0, y: 160, width: 160, height: 40)
        p.reveal(input1)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 68, accuracy: 1.0, "scaled fallback converts fixed bar depth into scroll-local coordinates")
        p.viewport.transform = .identity
        p.viewport.frame = host.view.bounds
        p.pinnedRoom.release()
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 0, accuracy: 0.5)
    }

    /// Verifies writer-held reveal responder-chain lifecycle and dynamic `scrollTerms` updates: blur release for
    /// `UITextField` and `UITextView`, `revealFocusedEditor` with nil editor, focus move across scrollers with
    /// `keyboardInset == 0`, reach-only `scrollTerms` not yanking user scroll, and `pinnedDepth` drops releasing
    /// held room (LLP 1123 D7, D14, "The writer").
    func testWriterHeldPinnedDepthResponderAndDynamicTermsLifecycle() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "first-responder lifecycle requires the hosted app responder chain")
        }
        let p = Presenter()
        let host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 320, height: 400)
        window.rootViewController = host
        window.makeKeyAndVisible()
        self.window = window
        p.viewport.frame = host.view.bounds
        host.view.addSubview(p.viewport)

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll", "scroll_inset_adjustment": "never"]],
            ["op": "create", "id": 2, "kind": "input", "style": [:]],
            ["op": "create", "id": 3, "kind": "textarea", "style": [:]],
            ["op": "create", "id": 4, "kind": "view", "style": ["overflow_y": "scroll", "scroll_inset_adjustment": "never"]],
            ["op": "create", "id": 5, "kind": "input", "style": [:]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "roots", "ids": [1, 4]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 400],
            ["op": "content", "id": 1, "w": 320, "h": 600],
            ["op": "frame", "id": 2, "x": 0, "y": 550, "w": 320, "h": 30],
            ["op": "frame", "id": 3, "x": 0, "y": 550, "w": 320, "h": 30],
            ["op": "frame", "id": 4, "x": 0, "y": 0, "w": 320, "h": 400],
            ["op": "content", "id": 4, "w": 320, "h": 600],
            ["op": "frame", "id": 5, "x": 0, "y": 20, "w": 320, "h": 30],
        ]))
        host.view.layoutIfNeeded()
        let list1 = try XCTUnwrap(p.views[1]), input1 = try XCTUnwrap(p.views[2]), area1 = try XCTUnwrap(p.views[3])
        let list4 = try XCTUnwrap(p.views[4]), input4 = try XCTUnwrap(p.views[5])
        let scroll1 = try XCTUnwrap(list1.scrollView as? ScrollView)
        list1.more.scrollTerms = ScrollTerms(pinnedDepth: 80)
        list1.writeTerms()
        list4.more.scrollTerms = ScrollTerms(pinnedDepth: 0)
        list4.writeTerms()

        // A blur releases the room on a later turn of the main queue (`textFieldDidEndEditing`,
        // `textViewDidEndEditing`): wait for it, within a bound, as `waitFor` does for a session
        func released(_ what: String, line: UInt = #line) {
            let deadline = Date().addingTimeInterval(10)
            while (list1.extras?.pinnedRoom ?? 0) > 0.5, Date() < deadline {
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
            }
            XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 0, accuracy: 0.5, what, line: line)
        }
        p.keyboardInset = 0
        p.keyboardTop = 300

        // Blur release with keyboard still up for UITextField and UITextView.
        let tf1 = try XCTUnwrap(input1.field)
        XCTAssertTrue(tf1.becomeFirstResponder())
        XCTAssertTrue(p.editor === input1)
        p.reveal(input1)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 68, accuracy: 0.5)
        tf1.resignFirstResponder()
        input1.textFieldDidEndEditing(tf1)
        released("UITextField blur releases room while keyboard stays up")

        let tv1 = try XCTUnwrap(area1.textArea)
        XCTAssertTrue(tv1.becomeFirstResponder())
        XCTAssertTrue(p.editor === area1)
        p.reveal(area1)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 68, accuracy: 0.5)
        tv1.resignFirstResponder()
        area1.textViewDidEndEditing(tv1)
        released("UITextView blur releases room while keyboard stays up")

        // revealFocusedEditor with nil editor releases held room.
        p.reveal(input1)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 68, accuracy: 0.5)
        XCTAssertNil(p.editor)
        p.revealFocusedEditor()
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 0, accuracy: 0.5, "revealFocusedEditor with nil editor releases room")

        // Focus move to another scroller while keyboardInset == 0 (e.g. sheet) releases previous scroller's room.
        XCTAssertTrue(tf1.becomeFirstResponder())
        p.reveal(input1)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 68, accuracy: 0.5)
        let tf4 = try XCTUnwrap(input4.field)
        XCTAssertTrue(tf4.becomeFirstResponder())
        XCTAssertTrue(p.editor === input4)
        input4.textFieldDidBeginEditing(tf4)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 0, accuracy: 0.5, "focus move with keyboardInset == 0 releases previous scroller's room")
        tf4.resignFirstResponder()

        // Dynamic scrollTerms batch update: a reach-only change does not yank user scroll back to the editor,
        // while dropping pinnedDepth (80 -> 0) releases the held room.
        XCTAssertTrue(tf1.becomeFirstResponder())
        XCTAssertTrue(p.editor === input1)
        p.reveal(input1)
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 68, accuracy: 0.5)
        scroll1.contentOffset.y = 50
        p.apply(wireBatch([[
            "op": "scrollTerms", "id": 1,
            "scrollTerms": [
                "reach": [12, 0, 0, 0],
                "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
                "pinnedDepth": 80,
            ],
        ]]))
        XCTAssertEqual(scroll1.contentOffset.y, 50, accuracy: 1.0, "reach-only scrollTerms change does not yank scroll back to editor")
        p.apply(wireBatch([[
            "op": "scrollTerms", "id": 1,
            "scrollTerms": [
                "reach": [0, 0, 0, 0],
                "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
                "pinnedDepth": 0,
            ],
        ]]))
        XCTAssertEqual(list1.extras?.pinnedRoom ?? 0, 0, accuracy: 0.5, "scrollTerms update dropping pinnedDepth releases room")
        tf1.resignFirstResponder()
    }

    func testTheFocusedFieldIsShownAboveABarPinnedOverItsScroller() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let session = try fixture()
        let p = session.presenter
        _ = Agent(session: session).tap(["id": Int(try node("tab-pinned").id)])
        waitFor("the pinned tab reaches its safe area") { self.pinnedLayoutReady(p) }
        let tabs = try XCTUnwrap(p.navigationHost.tabController)
        let nav = try XCTUnwrap(tabs.selectedViewController as? UINavigationController)
        let author = try node("pinned-author"), memo = try node("pinned-memo"), bar = try node("pinned-bar")
        let scroll = try XCTUnwrap(p.navigationHost.shownScroll(try node("pinned-scroll")))
        let base = scroll.contentInset.bottom
        XCTAssertGreaterThan(box(memo).minY, keys, "the fixture's last field starts where the keys will be")
        let top = box(nav.navigationBar).maxY

        func assertShown(_ field: NodeView, _ name: String, file: StaticString = #filePath, line: UInt = #line) {
            let r = box(field), cover = box(bar)
            XCTAssertLessThanOrEqual(r.maxY, cover.minY + 0.5, "\(name) above the pinned bar: \(r) over \(cover)", file: file, line: line)
            XCTAssertGreaterThanOrEqual(r.minY, top - 0.5, "\(name) below the navigation bar: \(r)", file: file, line: line)
            XCTAssertLessThanOrEqual(cover.maxY, keys + 0.5, "the bar rides the keys' top", file: file, line: line)
            let hit = hit(atCenterOf: field)
            XCTAssertTrue(hit?.isDescendant(of: field) == true, "\(name) takes a touch at its middle, not \(String(describing: hit))", file: file, line: line)
        }

        memo.textFieldDidBeginEditing(try XCTUnwrap(memo.field))
        setKeyboard(p, top: keys)
        waitFor("Memo clears the pinned bar") {
            self.fieldsShown([memo], below: top) && self.box(memo).maxY <= self.box(bar).minY + 0.5
                && self.box(bar).maxY <= self.keys + 0.5 && scroll.contentInset.bottom > base
        }
        assertShown(memo, "memo")
        XCTAssertGreaterThan(scroll.contentInset.bottom, base, "room below the content for the field at its end")

        let room = scroll.contentInset.bottom
        author.textFieldDidBeginEditing(try XCTUnwrap(author.field))
        setKeyboard(p, top: keys)
        waitFor("Author clears the pinned bar") {
            self.fieldsShown([author], below: top) && self.box(author).maxY <= self.box(bar).minY + 0.5
                && self.box(bar).maxY <= self.keys + 0.5
        }
        assertShown(author, "author")
        XCTAssertLessThanOrEqual(scroll.contentInset.bottom, room + 0.5, "no more room than it had")

        memo.field?.resignFirstResponder()
        author.field?.resignFirstResponder()
        setKeyboard(p, top: nil)
        waitFor("the keyboard's extra room is removed") {
            let high = max(-scroll.adjustedContentInset.top, scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height)
            return p.keyboardTop == nil && abs(scroll.contentInset.bottom - base) < 0.5 && scroll.contentOffset.y <= high + 0.5
        }
        XCTAssertEqual(scroll.contentInset.bottom, base, accuracy: 0.5, "the room goes back with the keyboard")
        let high = max(-scroll.adjustedContentInset.top, scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height)
        XCTAssertLessThanOrEqual(scroll.contentOffset.y, high + 0.5, "and the offset is within the content again")
    }

    /// A pinned bar rests at the route's native safe-area edge while its
    /// scroller reaches the window's bottom. The keyboard leaves while Memo
    /// remains the editing field; its extra room must be released.
    func testAPinnedBarAndItsScrollerRespectTheRoutesSafeArea() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let session = try fixture()
        let p = session.presenter
        _ = Agent(session: session).tap(["id": Int(try node("tab-pinned").id)])
        waitFor("the pinned tab reaches its safe area") { self.pinnedLayoutReady(p) }
        let bottom = try XCTUnwrap(safeAreaBottom(p))
        let bar = try node("pinned-bar"), memo = try node("pinned-memo")
        let scroll = try XCTUnwrap(p.navigationHost.shownScroll(try node("pinned-scroll")))
        let window = try XCTUnwrap(self.window)
        let base = scroll.contentInset.bottom
        func atRest(_ when: String, file: StaticString = #filePath, line: UInt = #line) {
            XCTAssertEqual(box(bar).maxY, bottom, accuracy: 0.5, "the pinned bar rests at the safe-area edge \(when)", file: file, line: line)
            XCTAssertEqual(box(scroll).maxY, window.bounds.maxY, accuracy: 0.5, "the scroller reaches the window bottom \(when)", file: file, line: line)
            XCTAssertEqual(scroll.adjustedContentInset.bottom, window.bounds.maxY - bottom, accuracy: 0.5, "UIKit preserves the native bottom inset \(when)", file: file, line: line)
        }
        atRest("at first")
        memo.textFieldDidBeginEditing(try XCTUnwrap(memo.field))
        setKeyboard(p, top: keys)
        waitFor("the pinned scroller gives the field room above the keys") {
            scroll.contentInset.bottom > base && self.box(bar).maxY <= self.keys + 0.5
        }
        XCTAssertGreaterThan(scroll.contentInset.bottom, base, "room for the field at the end, above the pinned bar")
        setKeyboard(p, top: nil)
        XCTAssertTrue(p.editing === memo, "hiding the keyboard leaves the field's edit active")
        waitFor("the pinned bar and scroller return to the safe area") {
            p.keyboardTop == nil && abs(self.box(bar).maxY - bottom) < 0.5
                && abs(self.box(scroll).maxY - window.bounds.maxY) < 0.5 && abs(scroll.contentInset.bottom - base) < 0.5
        }
        atRest("after the keyboard")
        XCTAssertEqual(scroll.contentInset.bottom, base, accuracy: 0.5, "the room goes with the keyboard, the field still focused")
    }

    func testTheCaretOfAGrowingTextAreaStaysAboveTheKeyboard() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let session = try fixture("EXACT_CARET_REVEAL_PLAN")
        let p = session.presenter
        let note = try node("note"), text = try XCTUnwrap(note.textArea)
        // Model editing without opening a keyboard; setKeyboard supplies
        // the guide and ownership for this caret-reveal test
        note.textViewDidBeginEditing(text)
        setKeyboard(p, top: keys)
        waitFor("the text area's viewport follows the keys") { abs(self.box(p.viewport).maxY - self.keys) < 0.5 }
        XCTAssertEqual(box(p.viewport).maxY, keys, accuracy: 0.5, "the viewport ends at the keys")
        let start = box(note).height
        // Typed as keys type: UIKit tells the delegate of each insertion
        for i in 1...14 {
            text.insertText(i == 1 ? "Line 1" : "\nLine \(i)")
            let end = try XCTUnwrap(text.selectedTextRange?.end)
            let caret = text.convert(text.caretRect(for: end), to: nil)
            XCTAssertLessThanOrEqual(caret.maxY, keys + 0.5, "line \(i)'s caret above the keys: \(caret)")
            XCTAssertGreaterThanOrEqual(caret.minY, box(p.viewport).minY - 0.5, "and inside the viewport: \(caret)")
            let hit = window?.hitTest(CGPoint(x: caret.midX, y: caret.midY), with: nil)
            XCTAssertTrue(hit?.isDescendant(of: note) == true, "nothing covers line \(i)'s caret: \(String(describing: hit))")
        }
        XCTAssertGreaterThan(box(note).height, start + 200, "the text area grew with its text: \(box(note))")
        setKeyboard(p, top: nil)
    }

    /// As in a browser, which shows the selection once an edit's `input`
    /// handlers have run: a handler that moves the focus elsewhere, or hides
    /// the text area, keeps the scroll it leaves.
    func testAnInputHandlerThatMovesTheFocusOrHidesTheTextAreaKeepsTheScroll() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let session = try fixture("EXACT_CARET_REVEAL_PLAN")
        let p = session.presenter
        let list = try XCTUnwrap(p.navigationHost.shownScroll(try node("list")))
        let jumper = try node("jumper"), far = try node("far"), jumping = try XCTUnwrap(jumper.textArea)
        jumper.textViewDidBeginEditing(jumping)
        setKeyboard(p, top: keys)
        waitFor("the input-handler fixture follows the keys") { abs(self.box(p.viewport).maxY - self.keys) < 0.5 }
        // The text area scrolled above the port, the far field still under the keys
        list.contentOffset.y += box(jumper).maxY - box(p.viewport).minY + 20
        XCTAssertLessThan(box(jumper).maxY, box(p.viewport).minY, "the text area starts above the port")
        XCTAssertGreaterThan(box(far).minY, keys, "the far field starts under the keys")
        jumping.insertText("x")
        XCTAssertTrue(p.editor === far, "the handler moved the focus to the far field")
        XCTAssertLessThan(box(jumper).maxY, box(p.viewport).minY, "the list is not scrolled back to the text area's caret: \(box(jumper))")
        far.field?.resignFirstResponder()
        let vanisher = try node("vanisher"), vanishing = try XCTUnwrap(vanisher.textArea)
        vanisher.textViewDidBeginEditing(vanishing)
        list.contentOffset.y += box(vanisher).maxY - box(p.viewport).minY + 20
        let offset = list.contentOffset.y
        XCTAssertLessThan(box(vanisher).maxY, box(p.viewport).minY, "the other text area starts above the port")
        vanishing.insertText("x")
        XCTAssertTrue(vanishing.isHidden, "the handler hid the text area (`visibility: hidden`)")
        XCTAssertEqual(list.contentOffset.y, offset, accuracy: 0.5, "the list is not scrolled to a hidden caret")
        setKeyboard(p, top: nil)
    }

    func testTheNativeRoutesEditorIsRevealedAfterItsPendingFill() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let session = try fixture(), p = session.presenter
        let route = try node("route-log"), field = try node("bench-reps")
        let scroll = try XCTUnwrap(p.navigationHost.shownScroll(try node("form-list")))
        try focus(field, in: p)
        p.listHost.onFill?(route.id, Data())
        XCTAssertTrue(session.fillInFlight)
        let rest = -scroll.adjustedContentInset.top
        scroll.contentOffset = CGPoint(x: 0, y: rest)
        XCTAssertGreaterThan(box(field).maxY, keys, "the editor starts beneath the keyboard")
        setKeyboard(p, top: keys)
        NotificationCenter.default.post(name: UIResponder.keyboardDidChangeFrameNotification, object: nil)
        waitFor("the fill lands and the editor clears the keyboard") {
            !session.fillInFlight && self.box(field).maxY <= self.keys + 0.5 && scroll.contentOffset.y > rest
        }
    }

    func testNativeKeyboardAvoidanceKeepsTheWindowsFoldAndRootSize() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let session = try fixture()
        let p = session.presenter, agent = Agent(session: session)
        let view = try XCTUnwrap(session.view)
        // Keep the safe-area assertion meaningful on windows without a home indicator
        let host = try XCTUnwrap(self.window?.rootViewController)
        host.additionalSafeAreaInsets.bottom += 20
        host.view.layoutIfNeeded()
        let root = try XCTUnwrap(p.root.subviews.first as? NodeView)
        p.apply(wireBatch([["op": "props", "id": Int(root.id), "set": ["viewportFit": "cover"]]]))
        view.setNeedsLayout()
        view.layoutIfNeeded()
        let safe = p.insets
        XCTAssertGreaterThan(safe.bottom, 0)
        let window = session.screenSize ?? p.viewportSize
        waitFor("UIKit reports the simulator's hinge") { foldKnown(p) }
        // The hinge's report asks for the layout that reads the fold's regions
        view.layoutIfNeeded()
        if p.hasFold {
            let fold = p.fold
            for policy in ["resizes-content", "resizes-visual", "overlays-content"] {
                p.apply(wireBatch([["op": "props", "id": Int(root.id), "set": ["interactiveWidget": policy]]]))
                setKeyboard(p, top: keys)
                XCTAssertGreaterThan(p.keyboardInset, 0)
                XCTAssertEqual(p.viewportSize, window)
                XCTAssertEqual(p.insets, safe)
                XCTAssertEqual(p.fold, fold, "keyboard avoidance preserves the device's real division regions")
                setKeyboard(p, top: nil)
                XCTAssertEqual(p.fold, fold)
            }
            return
        }
        for policy in ["resizes-content", "resizes-visual", "overlays-content"] {
            p.apply(wireBatch([["op": "props", "id": Int(root.id), "set": ["interactiveWidget": policy]]]))
            XCTAssertEqual(p.keyboardPolicy, policy)
            var fold = ViewportFold(posture: "folded", cols: 1, rows: 2,
                                    rects: try Segments.even(viewport: window, cols: 1, rows: 2, gap: 40))
            XCTAssertNil(agent.prefer(["fold": ["posture": "folded", "cols": 1, "rows": 2, "gap": 40]])["error"])
            XCTAssertEqual(p.fold, fold, "\(policy): the full grid before the keyboard")
            setKeyboard(p, top: keys)
            XCTAssertGreaterThan(p.keyboardInset, 0, "\(policy): the keyboard overlaps the viewport")
            XCTAssertEqual(p.insets, safe, "the owning route's keyboard preserves the other routes' safe area")
            XCTAssertEqual(p.viewportSize, window, "\(policy): the native application root keeps its size")
            XCTAssertEqual(p.fold, fold, "\(policy): keyboard avoidance does not change the window's division regions")
            let route = try XCTUnwrap(p.navigationHost.activeRoute)
            // The route's root lies in its content root, which ends at the keys' top under `resizes-content` and at the
            // route's safe area otherwise (LLP 1123 D3, D7)
            let foot = { route.view.convert(CGPoint(x: 0, y: route.view.bounds.maxY - route.view.safeAreaInsets.bottom), to: nil).y }
            let rootFoot = { self.box(route.node).maxY }
            XCTAssertEqual(rootFoot(), policy == "resizes-content" ? min(keys, foot()) : foot(), accuracy: 0.5)

            XCTAssertNil(agent.prefer(["fold": ["posture": "continuous"]])["error"])
            fold.posture = "continuous"
            XCTAssertEqual(p.fold, fold, "posture changes use the window's full regions while editing")
            setKeyboard(p, top: nil)
            XCTAssertEqual(p.fold, fold)

            setKeyboard(p, top: keys)
            XCTAssertNil(agent.prefer(["fold": ["gap": 80]])["error"])
            fold.rects = try Segments.even(viewport: window, cols: 1, rows: 2, gap: 80)
            XCTAssertEqual(p.fold, fold, "a new grid uses the full window while editing")
            setKeyboard(p, top: nil)
            XCTAssertEqual(p.fold, fold)

            let upperKeys = fold.rects[0].midY
            setKeyboard(p, top: upperKeys)
            XCTAssertEqual(p.viewportSize, window)
            XCTAssertEqual(p.fold, fold)
            XCTAssertEqual(rootFoot(), policy == "resizes-content" ? min(upperKeys, foot()) : foot(), accuracy: 0.5,
                           "only the editing route's content area changes")
            setKeyboard(p, top: nil)
            XCTAssertEqual(rootFoot(), foot(), accuracy: 0.5)
            XCTAssertEqual(p.fold, fold)
        }
        // Model a hardware fold reported after prefer's bounded discovery wait
        p.hasFold = true
        view.fit()
        XCTAssertNil(view.agentFold, "hardware detection discards the simulation")
        XCTAssertEqual(p.fold, .flat, "the view uses the device's geometry again")
        XCTAssertNotNil(agent.prefer(["fold": ["rows": 2]])["error"], "hardware keeps control of subsequent requests")
    }
}
#endif
