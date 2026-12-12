#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// A pop in a paired split's column keeps the person's act (LLP 1123 D6). The split's projection follows the pop on a
/// later turn than UIKit's call (`drainSplitProjection`): it takes the pop's Back in the act the pop carries, a
/// swipe's own or the one UIKit began the pop in, and the act ends once the owners have told the settled projection's
/// sample.
extension SearchLevelsIOSTests {
    /// The detail column's pop of its second route, then the folded list's pop of the detail.
    func testASwipeBackInAPairedSplitsColumnTakesItsBackInTheSwipesAct() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents a search only in a window scene") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "a pop recognizer tracks a real finger")
        }
        let fixture = try boot(fullScreen: true)
        try fixture.navigate("/book/a")
        try fixture.navigate("/push-b")
        waitFor("the folded detail holds both books", facts: { fixture.splitFacts }) { fixture.split.nested && fixture.split.detailRoutes.count == 2 }
        let keys = fixture.host.shownKeys
        guard keys.count == 3 else { return XCTFail("the router holds the list and both books: \(fixture.splitFacts)") }
        let presses = pressActs(fixture), swipes = swipeActs(fixture)
        let touch = try TouchRunner(self)
        defer { touch.connection.cancel() }
        var acts: [PersonAct] = []
        for (column, landing) in [("the detail", keys[1]), ("the folded list", keys[0])] {
            let act = try swipe(touch, fixture, swipes, across: 0.9, velocity: 600, hold: 0)
            waitFor("the swipe in \(column) goes back", facts: { fixture.splitFacts }) { fixture.host.selectedKey == landing }
            fixture.settle("the pop in \(column) settles")
            acts.append(act)
            XCTAssertTrue(presses.acts.elementsEqual(acts, by: ===), "the swipe in \(column) takes one Back, in its act: \(fixture.splitFacts)")
            XCTAssertEqual(presses.differences, [], "the routes UIKit popped are no difference at rest while their Back is owed")
            endsWithTheSample(act, fixture, "the swipe in \(column)")
        }
    }

    /// A swipe let go short of halfway, which UIKit cancels, then a swipe on the folded list that only shows the
    /// list, where the detail's first route has no Back of its own (LLP 1127 D12): no Back, and each act ends with
    /// the sample of the geometry the swipe left.
    func testASwipeThatTakesNoBackInAPairedSplitEndsItsActWithTheSample() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents a search only in a window scene") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "a pop recognizer tracks a real finger")
        }
        let fixture = try boot(fullScreen: true)
        try fixture.navigate("/book/a")
        waitFor("UIKit shows the detail", facts: { fixture.splitFacts }) { fixture.split.nested }
        let book = try XCTUnwrap(fixture.host.selectedKey)
        let presses = pressActs(fixture), swipes = swipeActs(fixture)
        let touch = try TouchRunner(self)
        defer { touch.connection.cancel() }

        let letGo = try swipe(touch, fixture, swipes, across: 0.25, velocity: 200, hold: 0.5)
        waitFor("UIKit restores the detail", facts: { fixture.splitFacts }) { fixture.split.list.transitionCoordinator == nil && fixture.split.searchState.pop == nil }
        fixture.settle("the cancelled pop settles")
        XCTAssertTrue(fixture.split.nested, fixture.splitFacts)
        endsWithTheSample(letGo, fixture, "the swipe let go")

        try fixture.navigate("/no-back")
        let shown = try swipe(touch, fixture, swipes, across: 0.9, velocity: 600, hold: 0)
        waitFor("the swipe shows the list", facts: { fixture.splitFacts }) { !fixture.split.nested && fixture.split.list.transitionCoordinator == nil }
        fixture.settle("the list's show settles")
        endsWithTheSample(shown, fixture, "the swipe that shows the list")
        XCTAssertEqual(fixture.host.selectedKey, book, "the router keeps the book: \(fixture.splitFacts)")
        XCTAssertTrue(presses.acts.isEmpty, "neither swipe is a Back: \(fixture.splitFacts)")
    }

    /// A pop the app drives outside any act carries none, an interactive one included, which no pop recognizer
    /// tracks; a pop UIKit begins inside the person's act, as its Back button does in the window's dispatch of the
    /// tap, carries that act.
    func testAPopInAPairedSplitTakesItsBackInTheActItBeganIn() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents a search only in a window scene") }
        let fixture = try boot()
        let presses = pressActs(fixture)
        try fixture.navigate("/book/a")
        defer { fixture.host.setAppDelegate(fixture.split.list, nil) }
        let driven = try holdPop(fixture)
        XCTAssertNil(fixture.split.searchState.pop?.act, "the app's interactive pop is no swipe")
        driven.interaction.finish()
        driven.interactive = false
        waitFor("the app's pop selects the library", facts: { fixture.splitFacts }) { fixture.host.selectedKey == fixture.list.key }
        fixture.settle("the app's pop settles")
        fixture.host.setAppDelegate(fixture.split.list, nil)
        XCTAssertTrue(presses.acts.elementsEqual([nil], by: ===), "the app's pop takes its Back in no act: \(fixture.splitFacts)")

        try fixture.navigate("/book/a")
        waitFor("UIKit shows the detail again", facts: { fixture.splitFacts }) { fixture.split.nested }
        var began: PersonAct?
        fixture.session.personAct {
            began = fixture.session.currentAct
            fixture.session.presenter.owners.beginViewChange()
            _ = fixture.split.list.popViewController(animated: true)
        }
        waitFor("the person's pop selects the library", facts: { fixture.splitFacts }) { fixture.host.selectedKey == fixture.list.key }
        fixture.settle("the person's pop settles")
        let act = try XCTUnwrap(began)
        XCTAssertTrue(presses.acts.elementsEqual([nil, act], by: ===), "the pop takes its Back in the act UIKit began it in: \(fixture.splitFacts)")
        endsWithTheSample(act, fixture, "the pop UIKit began in the act")
    }

    /// The act each press was dispatched in, nil for a press dispatched in none, and what navigation then read as a
    /// difference at rest (`NavigationHost.restDifference`).
    private final class Presses {
        var acts: [PersonAct?] = []
        var differences: [String] = []
    }

    private func pressActs(_ fixture: Fixture) -> Presses {
        let presses = Presses(), press = fixture.session.presenter.onPress
        fixture.session.presenter.onPress = { [weak session = fixture.session] id in
            presses.acts.append(session?.marksAct == true ? session?.currentAct : nil)
            if let difference = session?.presenter.navigationHost.restDifference { presses.differences.append(difference) }
            press?(id)
        }
        return presses
    }

    /// The act each swipe opened, read as the host's `willShow` returns: the one its pop carries, or the one that
    /// waits for the sample where the swipe is no Back.
    private final class SwipeActs: NSObject, UINavigationControllerDelegate {
        let state: SplitSearchState
        var opened: [PersonAct] = []
        init(_ state: SplitSearchState) { self.state = state }

        func navigationController(_ navigationController: UINavigationController, willShow viewController: UIViewController, animated: Bool) {
            guard let act = state.pop?.act?.act ?? state.ending?.act, !opened.contains(where: { $0 === act }) else { return }
            opened.append(act)
        }
    }

    /// Hears each column's `willShow` after the host, for the test's length.
    private func swipeActs(_ fixture: Fixture) -> SwipeActs {
        let swipes = SwipeActs(fixture.split.searchState)
        let columns = [fixture.split.list, fixture.split.detail], host = fixture.host
        for column in columns { host.setAppDelegate(column, swipes) }
        addTeardownBlock { [weak host] in
            for column in columns { host?.setAppDelegate(column, nil) }
        }
        return swipes
    }

    /// Swipe from the window's leading edge across `part` of its width at mid height, the finger held `hold` seconds
    /// before it lifts, with the owners' telling held from before the touch (`endsWithTheSample` lets it go). Answers
    /// the act the swipe opened.
    private func swipe(_ touch: TouchRunner, _ fixture: Fixture, _ swipes: SwipeActs, across part: CGFloat, velocity: Double, hold: Double) throws -> PersonAct {
        let window = try XCTUnwrap(self.window), before = swipes.opened.count
        var request = try TouchRunner.aim(CGPoint(x: 4, y: window.bounds.midY), in: window)
        let end = try TouchRunner.aim(CGPoint(x: window.bounds.width * part, y: window.bounds.midY), in: window)
        request.merge(["op": "drag", "to": end["point"]!, "screenTo": end["screen"]!, "press": 0.02, "hold": hold, "velocity": velocity]) { _, new in new }
        fixture.session.presenter.owners.beginViewChange()
        XCTAssertEqual(try touch.ask(request)["done"] as? Bool, true)
        XCTAssertEqual(swipes.opened.count, before + 1, "the swipe opens one act: \(fixture.splitFacts)")
        return try XCTUnwrap(swipes.opened.last, "the swipe opens its act")
    }

    /// `act`, whose pop has settled with the owners' telling held, is open until they tell the sample the pop's end
    /// brought, and ends with it.
    private func endsWithTheSample(_ act: PersonAct, _ fixture: Fixture, _ what: String) {
        waitForMainQueue("the turn an act nothing carries ends in")
        XCTAssertFalse(act.ended, "\(what): its act waits for the owners' sample")
        fixture.session.presenter.owners.endViewChange()
        waitFor("\(what): its act ends once the owners have told the sample") { act.ended }
        XCTAssertFalse(act.dropped, what)
    }
}
#endif
