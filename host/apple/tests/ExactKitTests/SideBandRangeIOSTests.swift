#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// A page that scrolls only down, under side bands it takes as insets (LLP 1123 D14), and a strip that scrolls only
/// sideways, under the bottom band, in a route's page viewport (`scripts/fixtures/side-band-range.contract`), as an app
/// that insets its viewport for the keyboard (`resizes-visual`) has them. Content that fits the axis a scroller
/// does not scroll gives UIKit no range there, so a person's fling ends where UIKit's own deceleration takes it: the
/// scroller leaves the rest UIKit proposes as it is, whichever way the finger drifted. Its checks read UIKit's public
/// state alone (the content size, the adjusted insets and the rest the scroll view's delegate leaves), so they hold
/// however the host clears the bands. One flings the page with a real touch and checks what a person sees.
final class SideBandRangeIOSTests: XCTestCase {
    private var window: UIWindow?
    private var session: ExactSession?

    override func tearDown() {
        session?.destroy()
        session = nil
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    /// The fixture booted in a window of `scene` that fills the screen, under the controller that adds the bands.
    private func booted(in scene: UIWindowScene) throws -> (session: ExactSession, host: UIViewController, window: UIWindow) {
        let session = ExactApp.shared.makeSession(label: "side-band-range")
        self.session = session
        let view = ExactView(session: session), host = UIViewController(), window = UIWindow(windowScene: scene)
        window.rootViewController = host
        window.makeKeyAndVisible()
        self.window = window
        host.view.addSubview(view)
        XCTAssertNil(session.boot(plan: try fixturePlan("SIDE_BAND_RANGE"), size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        return (session, host, window)
    }

    func testAFlingKeepsUIKitsRestUnderEverySideBand() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the safe area is a scene window's") }
        let (session, host, window) = try booted(in: scene)
        let p = session.presenter, agent = Agent(session: session)
        func node(_ testId: String) throws -> NodeView { try XCTUnwrap(p.views.values.first { $0.props["testId"] == testId }, testId) }
        func scroll(_ testId: String) throws -> ScrollView { try XCTUnwrap(try node(testId).scroll, testId) }
        func windowBox(_ testId: String) -> CGRect? { (try? node(testId)).map { $0.convert($0.bounds, to: nil) } }
        // The writer has written the bands over both scrollers
        func settled() -> Bool {
            guard !agent.nativeInFlight(), let page = try? scroll("page"), let strip = try? scroll("strip") else { return false }
            let band = host.view.safeAreaInsets, i = page.adjustedContentInset
            return abs(i.left - band.left) < 0.5 && abs(i.right - band.right) < 0.5 && abs(strip.adjustedContentInset.bottom - band.bottom) < 0.5
        }
        // A lift drifting toward each side of each axis, UIKit's projection of it clamped to the range UIKit has
        func lifts(_ sv: ScrollView, _ name: String) {
            let lift = #selector(UIScrollViewDelegate.scrollViewWillEndDragging(_:withVelocity:targetContentOffset:))
            XCTAssertTrue(sv.delegate?.responds(to: lift) == true, "\(name): the scroll view's delegate hears a lift")
            let i = sv.adjustedContentInset, rate = sv.decelerationRate.rawValue, reach = rate / (1 - rate)
            let clamp = { (at: CGFloat, low: CGFloat, high: CGFloat) in min(max(at, low), max(low, high)) }
            for velocity in [CGPoint(x: 0.8, y: -1.5), CGPoint(x: -0.8, y: 1.5), CGPoint(x: 1.5, y: 0.8), CGPoint(x: -1.5, y: -0.8)] {
                let proposed = CGPoint(x: clamp(sv.contentOffset.x + velocity.x * reach, -i.left, sv.contentSize.width + i.right - sv.bounds.width),
                                       y: clamp(sv.contentOffset.y + velocity.y * reach, -i.top, sv.contentSize.height + i.bottom - sv.bounds.height))
                var rest = proposed
                sv.delegate?.scrollViewWillEndDragging?(sv, withVelocity: velocity, targetContentOffset: &rest)
                XCTAssertEqual(rest, proposed, "\(name): a lift at \(velocity) keeps the rest UIKit proposes")
            }
        }

        // The route lies in a page viewport, which holds the page
        let viewport = try XCTUnwrap(p.navigationHost.controllers[try node("route").id]?.contentViewport, "the route has a page viewport")
        XCTAssertTrue(try scroll("page").isDescendant(of: viewport), "the page lies in the route's page viewport")
        let base = host.view.safeAreaInsets
        // Bands added to the screen's own: one on the left, one on the right, a turned iPhone's on both sides, the tab
        // bar's rail beside an open iPhone Duo's routes, and a sidebar's width beside a split view's column
        let bands: [(String, UIEdgeInsets)] = [
            ("a left band", UIEdgeInsets(top: 0, left: 84, bottom: 0, right: 0)),
            ("a right band", UIEdgeInsets(top: 0, left: 0, bottom: 0, right: 84)),
            ("a turned iPhone's bands", UIEdgeInsets(top: 0, left: 59, bottom: 0, right: 59)),
            ("a tab rail's band", UIEdgeInsets(top: max(0, 82 - base.top), left: 0, bottom: max(0, 34 - base.bottom), right: max(0, 84 - base.right))),
            ("a sidebar's band", UIEdgeInsets(top: 0, left: 320, bottom: 0, right: 0)),
        ]
        for ignore in ["container", "container left right"] {
            if ignore != "container" {
                let route = try node("route"), was = route.style["safe_area_ignore"]
                p.press(try node("sides").id)
                waitFor("the route takes \(ignore)", cap: 5) { route.style["safe_area_ignore"] != was }
            }
            for (added, extra) in bands {
                host.additionalSafeAreaInsets = extra
                waitFor("the route ignoring \(ignore) under \(added)", cap: 5, facts: {
                    "safe area \(host.view.safeAreaInsets), page \(String(describing: (try? scroll("page"))?.adjustedContentInset)), strip \(String(describing: (try? scroll("strip"))?.adjustedContentInset))"
                }) { settled() }
                let name = "under \(added), \(host.view.safeAreaInsets), in a route ignoring \(ignore)"
                let page = try scroll("page"), strip = try scroll("strip"), i = page.adjustedContentInset, s = strip.adjustedContentInset
                let v = viewport.adjustedContentInset
                XCTAssertLessThanOrEqual(page.contentSize.width + i.left + i.right, page.bounds.width + 0.5, "\(name): the page has no sideways range")
                XCTAssertLessThanOrEqual(viewport.contentSize.width + v.left + v.right, viewport.bounds.width + 0.5, "\(name): nor does its page viewport")
                XCTAssertLessThanOrEqual(strip.contentSize.height + s.top + s.bottom, strip.bounds.height + 0.5, "\(name): the strip has no range down")
                XCTAssertEqual(try XCTUnwrap(windowBox("content")).minX, host.view.safeAreaInsets.left, accuracy: 0.5, "\(name): the page's content rests past the left band")
                page.contentOffset.y = page.contentSize.height / 2
                strip.contentOffset.x = strip.contentSize.width / 2
                lifts(page, "the page \(name)")
                lifts(strip, "the strip \(name)")
                // The route hears its page viewport's lift in a debug build alone, to check the viewport's range
                #if DEBUG
                lifts(viewport, "the route's page viewport \(name)")
                #endif
            }
        }

        // Content wider than the port keeps that range for a script, rewrites D14's side inset so UIKit's
        // `.automatic` adjustment does not double it, and a lift drifting along it still leaves UIKit's rest as it is
        p.press(try node("wide").id)
        waitFor("the page's content is wide and its side insets stay single", cap: 5, facts: {
            "safe area \(host.view.safeAreaInsets), page \(String(describing: (try? scroll("page"))?.adjustedContentInset)), width \(String(describing: (try? scroll("page"))?.contentSize.width))"
        }) { settled() && abs(((try? scroll("page"))?.contentSize.width ?? 0) - 2000) < 0.5 }
        let page = try scroll("page")
        XCTAssertEqual(page.adjustedContentInset.right, host.view.safeAreaInsets.right, accuracy: 0.5, "D14 rewrites the right band instead of doubling UIKit's adjustment")
        XCTAssertEqual(page.adjustedContentInset.left, host.view.safeAreaInsets.left, accuracy: 0.5, "D14 rewrites the left band instead of doubling UIKit's adjustment")
        page.contentOffset.y = page.contentSize.height / 2
        lifts(page, "the page with wide content")
    }

    /// What a person feels: a fling toward the top of a page under a tab rail's band, its finger drifting either way,
    /// runs through UIKit's own pan and deceleration, coasts past the top and comes back to it, and never moves the page
    /// sideways. A rest the lift changed would creep to the top instead, with no bounce.
    func testAFlingUnderASideBandBouncesAtTheTopAndStaysPut() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the safe area is a scene window's") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "a person's fling runs UIKit's own pan and deceleration")
        }
        let touch = try TouchRunner(self)
        let (session, host, window) = try booted(in: scene)
        let p = session.presenter, agent = Agent(session: session), base = host.view.safeAreaInsets
        host.additionalSafeAreaInsets = UIEdgeInsets(top: max(0, 82 - base.top), left: 0, bottom: max(0, 34 - base.bottom), right: max(0, 84 - base.right))
        let page = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "page" }?.scroll)
        waitFor("the page takes the band", cap: 5) { !agent.nativeInFlight() && abs(page.adjustedContentInset.right - host.view.safeAreaInsets.right) < 0.5 }
        touch.waitForWindow(window)
        // From as far below the top as the drag travels and 100 points more, the drag inside the part of the page shown
        let shown = page.convert(page.bounds, to: window).intersection(window.bounds)
        let travel = min(300, shown.height / 2), top = -page.adjustedContentInset.top, rest = page.contentOffset.x
        let samples = OffsetSamples(page)
        defer { samples.stop() }
        for drift: CGFloat in [-60, 60] {
            page.contentOffset.y = top + travel + 100
            samples.reset()
            let from = CGPoint(x: shown.midX, y: shown.minY + shown.height / 5)
            var drag = try TouchRunner.aim(from, in: window)
            let end = try TouchRunner.aim(CGPoint(x: from.x + drift, y: from.y + travel), in: window)
            drag.merge(["op": "drag", "to": end["point"]!, "screenTo": end["screen"]!, "press": 0.0, "hold": 0.0, "velocity": 1800]) { _, new in new }
            XCTAssertEqual(try touch.ask(drag)["done"] as? Bool, true)
            waitFor("the coast ends", cap: 10) { !samples.coasting.isEmpty && !page.isDragging && !page.isDecelerating }
            let deepest = samples.coasting.map(\.y).min() ?? top
            XCTAssertLessThan(deepest, top - 10, "drifting \(drift): the coast passes the top")
            XCTAssertEqual(page.contentOffset.y, top, accuracy: 0.5, "drifting \(drift): and comes back to it")
            XCTAssertTrue(samples.all.allSatisfy { abs($0.x - rest) < 0.5 }, "drifting \(drift): the page never moves sideways")
            XCTAssertEqual(page.contentOffset.x, rest, accuracy: 0.5, "drifting \(drift): nor rests sideways")
        }
    }
}

/// A scroll view's offset on every frame the display shows, and those it shows while UIKit decelerates it after a lift.
private final class OffsetSamples: NSObject {
    private let scroll: UIScrollView
    private var link: CADisplayLink?
    private(set) var all: [CGPoint] = [], coasting: [CGPoint] = []

    init(_ scroll: UIScrollView) {
        self.scroll = scroll
        super.init()
        let link = CADisplayLink(target: self, selector: #selector(tick))
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    @objc private func tick() {
        all.append(scroll.contentOffset)
        if scroll.isDecelerating { coasting.append(scroll.contentOffset) }
    }
    func reset() { all = []; coasting = [] }
    func stop() { link?.invalidate(); link = nil }
}
#endif
