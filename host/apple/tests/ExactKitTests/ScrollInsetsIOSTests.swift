#if os(iOS)
@testable import ExactKit
@testable import ExactGroupedLists
import ExactCore
import UIKit
import XCTest

/// D14's one writer of a scroller's insets (LLP 1123): the kernel's terms, the authored rows and
/// UIKit's band and adjustment, written as one content inset and two indicator insets.
@MainActor
final class ScrollInsetsIOSTests: XCTestCase {
    private var window: UIWindow?
    /// The presenter of a test that has one, which its nodes hold weakly.
    private var presenter: Presenter?

    override func tearDown() {
        window = nil
        presenter = nil
        super.tearDown()
    }

    /// The inline bar's height, measured before a large title collapses, is the height UIKit's own bar collapses to once
    /// its scroll view scrolls the title away (LLP 1123 D14, the title's part; `InlineBar`): 54 points on the iPhone 18
    /// Pro, from 106; the closed iPhone Duo shows the title inline at 58 throughout.
    func testTheInlineBarIsTheHeightALargeTitleCollapsesTo() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a navigation bar lays out in a scene window") }
        let page = UIViewController(), scroll = UIScrollView()
        page.view = scroll
        page.title = "Title"
        page.navigationItem.largeTitleDisplayMode = .always
        scroll.contentSize = CGSize(width: 1, height: 4000)
        let navigation = UINavigationController(rootViewController: page)
        navigation.navigationBar.prefersLargeTitles = true
        let window = UIWindow(windowScene: scene)
        window.rootViewController = navigation
        window.makeKeyAndVisible()
        self.window = window
        let bar = navigation.navigationBar
        func until(_ what: String, _ done: () -> Bool) {
            let deadline = Date().addingTimeInterval(5)
            while !done(), Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
            XCTAssertTrue(done(), what)
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.3))
        scroll.contentOffset.y = -scroll.adjustedContentInset.top
        RunLoop.main.run(until: Date().addingTimeInterval(0.3))
        let inline = InlineBar.height(beside: bar)
        scroll.setContentOffset(CGPoint(x: 0, y: 600), animated: false)
        until("the title collapses to the inline bar") { abs(bar.bounds.height - inline) < 0.5 }
    }

    func testTheOccupiedDepthIsTheLargerTermAndThePlatformsAdjustmentIsLeftOut() {
        let band: [CGFloat] = [62, 0, 34, 0]
        let automatic = band, never: [CGFloat] = [0, 0, 0, 0]
        let rows = ScrollInsetsIOS.Rows()
        // Nothing reserved: UIKit's adjustment covers the band, and an adjustment past the band is
        // not taken back
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: .init(), rows: rows, band: band, platform: automatic).content, .zero)
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: .init(), rows: rows, band: band, platform: [82, 0, 34, 0]).content.top, 0)
        // A 50-point bar under the band: the writer adds the 50 UIKit leaves; under `never`, all 112
        let bar = ScrollInsetsIOS.Terms(reserved: [112, nil, nil, nil])
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: bar, rows: rows, band: band, platform: automatic).content.top, 50)
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: bar, rows: rows, band: band, platform: never).content.top, 112)
        // `reserved` replaces the band, unclamped: a negative inset's 27 under a 62-point band takes
        // 35 from UIKit's adjustment, and is written whole under `never`
        let reduced = ScrollInsetsIOS.Terms(reserved: [27, nil, nil, nil])
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: reduced, rows: rows, band: band, platform: automatic).content.top, -35)
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: reduced, rows: rows, band: band, platform: never).content.top, 27)
        // A band a scroller above took is no term, and UIKit's adjustment there is cancelled
        let under = ScrollInsetsIOS.Terms(bandReaches: [false, true, true, true])
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: under, rows: rows, band: [30, 0, 34, 0], platform: [30, 0, 34, 0]).content.top, -30)
        // The keyboard covers the band rather than adding to it
        let keyboard = ScrollInsetsIOS.Terms(keyboard: [0, 0, 328, 0])
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: keyboard, rows: rows, band: band, platform: automatic).content.bottom, 294)
        // Ignoring the container region on the top cancels UIKit's adjustment there
        let ignores = ScrollInsetsIOS.Terms(container: [false, true, true, true])
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: ignores, rows: rows, band: band, platform: automatic).content.top, -62)
        let ignoresBar = ScrollInsetsIOS.Terms(reserved: [112, nil, nil, nil], container: [false, true, true, true])
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: ignoresBar, rows: rows, band: band, platform: automatic).content.top, -62, "what it reserves is the container's too")
        // The authored and held terms add; a negative authored inset may take from the result
        var authored = rows
        authored.authored = [10, 0, -4, 0]
        let held = ScrollInsetsIOS.insets(terms: bar, rows: authored, held: [5, 0, 0, 0], band: band, platform: automatic)
        XCTAssertEqual([held.content.top, held.content.bottom], [65, -4])
        // Each edge is its own, the sides included
        let sides = ScrollInsetsIOS.insets(terms: .init(), rows: rows, band: [62, 21, 34, 44], platform: never)
        XCTAssertEqual(sides.content, UIEdgeInsets(top: 62, left: 44, bottom: 34, right: 21))
        // A native list's layout clears what it consumes: an 84-point side band it consumes whole is none of the
        // writer's, 20 reserved past it is, UIKit's adjustment over the consumed depth is cancelled, and the horizontal
        // indicator, which the layout does not move, still takes the occupied depth, and so does the vertical one, the
        // band being none of the device's own (D14's indicator rule)
        let side: [CGFloat] = [0, 84, 0, 0], consumed: [CGFloat] = [0, 84, 0, 0]
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: .init(), rows: rows, band: side, platform: never, consumed: consumed).content.right, 0)
        let reserved = ScrollInsetsIOS.Terms(reserved: [nil, 104, nil, nil])
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: reserved, rows: rows, band: side, platform: never, consumed: consumed).content.right, 20)
        let adjusted = ScrollInsetsIOS.insets(terms: .init(), rows: rows, band: side, platform: side, consumed: consumed)
        XCTAssertEqual([adjusted.content.right, adjusted.verticalIndicator.right, adjusted.horizontalIndicator.right], [-84, 84, 84])
        // On an edge whose region it ignores, the consumed depth is none of the writer's either way
        let ignored = ScrollInsetsIOS.Terms(container: [true, false, true, true])
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: ignored, rows: rows, band: side, platform: never, consumed: consumed).content.right, 0)
        // A shallower reservation does not write a negative inset to undo what the layout already cleared
        let shallower = ScrollInsetsIOS.Terms(reserved: [nil, 20, nil, nil])
        XCTAssertEqual(ScrollInsetsIOS.insets(terms: shallower, rows: rows, band: side, platform: never, consumed: consumed).content.right, 0)
    }

    func testTheIndicatorsTakeTheOccupiedDepthUnlessTheirAdjustmentIsNone() {
        var rows = ScrollInsetsIOS.Rows()
        rows.verticalIndicator = [2, 0, 0, 0]
        let bar = ScrollInsetsIOS.Terms(reserved: [112, nil, nil, nil])
        let follow = ScrollInsetsIOS.insets(terms: bar, rows: rows, band: [62, 0, 34, 0], platform: [62, 0, 34, 0])
        XCTAssertEqual([follow.verticalIndicator.top, follow.verticalIndicator.bottom, follow.horizontalIndicator.top], [114, 34, 112])
        rows.indicatorsFollow = false
        let none = ScrollInsetsIOS.insets(terms: bar, rows: rows, band: [62, 0, 34, 0], platform: [62, 0, 34, 0])
        XCTAssertEqual([none.verticalIndicator.top, none.verticalIndicator.bottom], [2, 0])
    }

    /// D14's indicator rule (LLP 1123): with UIKit's adjustment off, each indicator inset is a baseline plus the authored
    /// term, the baseline the whole occupied depth where anything beyond the device's own band covers the content, and
    /// over that band alone none, or the band under a positive authored term, as UIKit's adjustment gives a write; a
    /// large title's part is its inline bar's; a padding mask is a floor; under `none`, the authored terms alone.
    func testTheIndicatorsClearWhatCoversTheContentAndLieOverTheDevicesOwnBand() {
        let rows = ScrollInsetsIOS.Rows(), none: [CGFloat] = [0, 0, 0, 0]
        let strip: [CGFloat] = [0, 84, 34, 0]
        // The Duo's side strip and home indicator alone: the indicators lie over them, as UIKit's own do
        let bare = ScrollInsetsIOS.insets(terms: .init(), rows: rows, band: strip, platform: none, device: strip)
        XCTAssertEqual([bare.verticalIndicator, bare.horizontalIndicator], [.zero, .zero])
        // 84 more beside the strip, as a controller's additional inset gives: the whole depth, on either indicator
        let added = ScrollInsetsIOS.insets(terms: .init(), rows: rows, band: [0, 168, 34, 0], platform: none, device: strip)
        XCTAssertEqual([added.verticalIndicator.right, added.horizontalIndicator.right, added.verticalIndicator.bottom], [168, 168, 0])
        // A navigation bar over the 18 Pro's top band clears the bar
        let bar = ScrollInsetsIOS.insets(terms: .init(), rows: rows, band: [116, 0, 34, 0], platform: [116, 0, 34, 0], device: [62, 0, 34, 0])
        XCTAssertEqual([bar.verticalIndicator.top, bar.verticalIndicator.bottom], [116, 0])
        // A positive authored term over the device's band alone brings the band; a negative one is written as it is
        var authored = rows
        authored.verticalIndicator = [0, 20, -6, 0]
        let terms = ScrollInsetsIOS.insets(terms: .init(), rows: authored, band: strip, platform: none, device: strip)
        XCTAssertEqual([terms.verticalIndicator.right, terms.verticalIndicator.bottom], [104, -6])
        // A large title's part is its inline bar's, 116 under a title expanded to 168; a deeper reservation keeps its depth
        let top: [CGFloat] = [168, 0, 34, 0], island: [CGFloat] = [62, 0, 34, 0]
        let title = ScrollInsetsIOS.insets(terms: .init(), rows: rows, band: top, platform: top, device: island, title: 116)
        XCTAssertEqual(title.verticalIndicator.top, 116)
        let deeper = ScrollInsetsIOS.insets(terms: .init(reserved: [200, nil, nil, nil]), rows: rows, band: top, platform: top,
                                            device: island, title: 116)
        XCTAssertEqual(deeper.verticalIndicator.top, 200)
        // A padding mask is a floor under `auto`; under `none` the authored terms alone are written and the mask clips
        let mask: [CGFloat] = [8, 8, 8, 8]
        let masked = ScrollInsetsIOS.insets(terms: .init(), rows: rows, band: strip, platform: none, device: strip, mask: mask)
        XCTAssertEqual(masked.verticalIndicator, UIEdgeInsets(top: 8, left: 8, bottom: 8, right: 8))
        let reserved = ScrollInsetsIOS.Terms(reserved: [112, nil, nil, nil])
        let deep = ScrollInsetsIOS.insets(terms: reserved, rows: rows, band: island, platform: island, device: island, mask: mask)
        XCTAssertEqual([deep.verticalIndicator.top, deep.verticalIndicator.bottom], [112, 8])
        var unfollowed = rows
        unfollowed.indicatorsFollow = false
        unfollowed.verticalIndicator = [3, 0, 0, 0]
        let off = ScrollInsetsIOS.insets(terms: reserved, rows: unfollowed, band: island, platform: island, device: island, mask: mask)
        XCTAssertEqual(off.verticalIndicator, UIEdgeInsets(top: 3, left: 0, bottom: 0, right: 0))
    }

    /// The writer draws the indicators where UIKit's own scroll view does, in a window a scene holds, so with the
    /// device's own band: an Exact scroll view it writes and a UIKit one under UIKit's adjustment, the same term written
    /// to each, with the device's band alone and with 84 points added beside it. A term on one edge moves only that
    /// edge's indicator under the writer, where UIKit's adjustment can move the other one too (D14's deliberate
    /// difference), so a write is compared on its own edge's indicator.
    func testTheWriterDrawsTheIndicatorsWhereUIKitDoes() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the device's own band is a scene window's") }
        let right = UIEdgeInsets(top: 0, left: 0, bottom: 0, right: 20), bottom = UIEdgeInsets(top: 0, left: 0, bottom: 20, right: 0)
        for added in [UIEdgeInsets.zero, UIEdgeInsets(top: 0, left: 0, bottom: 0, right: 84)] {
            for (name, written) in [("nothing", UIEdgeInsets.zero), ("20 on the right", right), ("20 at the bottom", bottom)] {
                let root = UIViewController()
                root.additionalSafeAreaInsets = added
                let window = UIWindow(windowScene: scene)
                window.frame = scene.coordinateSpace.bounds
                window.rootViewController = root
                window.makeKeyAndVisible()
                defer { window.isHidden = true }
                let exact = ScrollView(frame: root.view.bounds), uikit = UIScrollView(frame: root.view.bounds)
                for s in [exact, uikit] {
                    s.contentInsetAdjustmentBehavior = .never
                    s.contentSize = CGSize(width: root.view.bounds.width * 3, height: root.view.bounds.height * 4)
                    root.view.addSubview(s)
                }
                window.layoutIfNeeded()
                uikit.verticalScrollIndicatorInsets = written
                uikit.horizontalScrollIndicatorInsets = written
                var rows = ScrollInsetsIOS.Rows()
                rows.adjustment = .never
                rows.verticalIndicator = ScrollInsetsIOS.edges(written)
                rows.horizontalIndicator = ScrollInsetsIOS.edges(written)
                ScrollInsetsIOS.write(exact, in: root.view, terms: .init(), rows: rows)
                XCTAssertEqual(exact.automaticallyAdjustsScrollIndicatorInsets, written == .zero)
                window.layoutIfNeeded()
                func bars(_ s: UIScrollView) throws -> (vertical: CGRect, horizontal: CGRect) {
                    s.flashScrollIndicators()
                    window.layoutIfNeeded()
                    let found = s.subviews.filter { String(describing: type(of: $0)) == "_UIScrollViewScrollIndicator" }
                    for bar in found { bar.layer.removeAllAnimations(); bar.alpha = 1 }
                    let rects = found.map { window.convert($0.bounds, from: $0) }
                    return (try XCTUnwrap(rects.first { $0.height > $0.width }), try XCTUnwrap(rects.first { $0.width > $0.height }))
                }
                let mine = try bars(exact), own = try bars(uikit), at = "\(name), \(added.right) added"
                if written != bottom { XCTAssertEqual(mine.vertical.minX, own.vertical.minX, accuracy: 0.5, "the vertical indicator, \(at)") }
                if written != right { XCTAssertEqual(mine.horizontal.maxY, own.horizontal.maxY, accuracy: 0.5, "the horizontal indicator, \(at)") }
                exact.removeFromSuperview(); uikit.removeFromSuperview()
            }
        }
        // Check pure D14 indicator math across signed terms on bare-band edges, large-title inline
        // collapse, and padding masks shallower and deeper than the obstruction (LLP 1123 D14)
        var signedRows = ScrollInsetsIOS.Rows()
        signedRows.verticalIndicator = [0, -10, -8, 0]
        signedRows.horizontalIndicator = [0, -10, -8, 0]
        let bareBand = ScrollInsetsIOS.insets(terms: .init(), rows: signedRows, band: [59, 0, 34, 0],
                                              platform: [0, 0, 0, 0], device: [59, 0, 34, 0])
        XCTAssertEqual(bareBand.verticalIndicator.bottom, -8, "negative authored term on bare band stays signed without adding device band")
        let titleCollapsed = ScrollInsetsIOS.insets(terms: .init(), rows: .init(), band: [110, 0, 34, 0],
                                                    platform: [0, 0, 0, 0], device: [59, 0, 34, 0], title: 54)
        XCTAssertEqual(titleCollapsed.verticalIndicator.top, 0, "collapsed inline title within device band yields bare-band 0")
        let shallowMask = ScrollInsetsIOS.insets(terms: .init(), rows: .init(), band: [96, 0, 34, 0],
                                                 platform: [0, 0, 0, 0], device: [59, 0, 34, 0], mask: [20, 0, 0, 0])
        XCTAssertEqual(shallowMask.verticalIndicator.top, 96, "mask shallower than obstruction keeps obstruction depth")
        let deepMask = ScrollInsetsIOS.insets(terms: .init(), rows: .init(), band: [96, 0, 34, 0],
                                              platform: [0, 0, 0, 0], device: [59, 0, 34, 0], mask: [120, 0, 0, 0])
        XCTAssertEqual(deepMask.verticalIndicator.top, 120, "mask deeper than obstruction acts as floor")
    }

    func testTheTermsAndRowsAreReadAsTheKernelAndTheHostGiveThem() throws {
        let json = #"{"id":4,"scrollTerms":{"reach":[47,0,34,0],"reserved":[97,null,74,null],"keyboard":[0,0,328,0],"bandReaches":[true,true,false,true],"container":[true,false,true,true],"pinnedDepth":56}}"#
        let reply = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])
        let terms = try XCTUnwrap(ScrollInsetsIOS.Terms(reply: reply))
        XCTAssertEqual(terms, .init(reach: [47, 0, 34, 0], reserved: [97, nil, 74, nil], keyboard: [0, 0, 328, 0],
                                    bandReaches: [true, true, false, true], container: [true, false, true, true], pinnedDepth: 56))
        let nullDepth = #"{"id":4,"scrollTerms":{"reach":[0,0,0,0],"reserved":[null,null,null,null],"keyboard":[0,0,0,0],"bandReaches":[true,true,true,true],"container":[true,true,true,true],"pinnedDepth":null}}"#
        let nullReply = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(nullDepth.utf8)) as? [String: Any])
        XCTAssertNil(try XCTUnwrap(ScrollInsetsIOS.Terms(reply: nullReply)).pinnedDepth)
        for bad in ["true", "false", #""56""#, "-1", "{}"] {
            let badJson = #"{"id":4,"scrollTerms":{"reach":[0,0,0,0],"reserved":[null,null,null,null],"keyboard":[0,0,0,0],"bandReaches":[true,true,true,true],"container":[true,true,true,true],"pinnedDepth":"# + bad + "}}"
            let badReply = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(badJson.utf8)) as? [String: Any])
            XCTAssertNil(ScrollInsetsIOS.Terms(reply: badReply), "malformed pinnedDepth \(bad) must be rejected")
        }
        let crossTrue = #"{"id":4,"scrollTerms":{"reach":[0,0,0,0],"reserved":[null,null,null,null],"keyboard":[0,0,0,0],"bandReaches":[true,true,true,true],"container":[true,true,true,true],"crossAxisX":true,"pinnedDepth":null}}"#
        let crossTrueReply = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(crossTrue.utf8)) as? [String: Any])
        XCTAssertTrue(try XCTUnwrap(ScrollInsetsIOS.Terms(reply: crossTrueReply)).crossAxisX)
        let crossBad = #"{"id":4,"scrollTerms":{"reach":[0,0,0,0],"reserved":[null,null,null,null],"keyboard":[0,0,0,0],"bandReaches":[true,true,true,true],"container":[true,true,true,true],"crossAxisX":1}}"#
        let crossBadReply = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(crossBad.utf8)) as? [String: Any])
        XCTAssertNil(ScrollInsetsIOS.Terms(reply: crossBadReply), "non-boolean crossAxisX must be rejected")
        XCTAssertNil(ScrollInsetsIOS.Terms(reply: ["id": 3]))
        let style: NodeStyle = ["scroll_content_inset_top": .number(10), "scroll_content_inset_bottom": .number(-20),
                                "scroll_inset_adjustment": .string("never"), "scroll_indicator_adjustment": .string("none"),
                                "scroll_vertical_indicator_insets_right": .number(3), "scroll_horizontal_indicator_insets_left": .number(5)]
        let rows = ScrollInsetsIOS.Rows(style: style)
        XCTAssertEqual(rows.authored, [10, 0, -20, 0])
        XCTAssertEqual(rows.verticalIndicator, [0, 3, 0, 0])
        XCTAssertEqual(rows.horizontalIndicator, [0, 0, 0, 5])
        XCTAssertEqual(rows.adjustment, .never)
        XCTAssertFalse(rows.indicatorsFollow)
        XCTAssertEqual(ScrollInsetsIOS.Rows(style: [:]), ScrollInsetsIOS.Rows())
        XCTAssertEqual(ScrollInsetsIOS.Rows(style: ["scroll_inset_adjustment": .string("scrollable-axes")]).adjustment, .scrollableAxes)
        XCTAssertEqual(ScrollInsetsIOS.Rows(style: ["scroll_inset_adjustment": .string("always")]).adjustment, .always)
    }

    func testAWriteGivesUIKitsAdjustedInsetsAndKeepsTheScrollTop() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        let (scroll, owner) = try scrollView(in: scene)
        let band = owner.safeAreaInsets
        // A 50-point bar under the band: UIKit's adjusted inset is the bar's far side, under the
        // policy's adjustment or under `never`, the content at rest at its top either way
        let bar = ScrollInsetsIOS.Terms(reserved: [band.top + 50, nil, nil, nil])
        var indicated = ScrollInsetsIOS.Rows()
        indicated.horizontalIndicator = [0, 0, 7, 0]
        ScrollInsetsIOS.write(scroll, in: owner, terms: bar, rows: indicated)
        XCTAssertEqual(scroll.adjustedContentInset.top, band.top + 50)
        XCTAssertEqual(scroll.contentOffset.y, -(band.top + 50), "at rest")
        XCTAssertFalse(scroll.automaticallyAdjustsScrollIndicatorInsets)
        XCTAssertEqual(scroll.verticalScrollIndicatorInsets.top, band.top + 50)
        XCTAssertEqual([scroll.horizontalScrollIndicatorInsets.top, scroll.horizontalScrollIndicatorInsets.bottom], [band.top + 50, band.bottom + 7])
        var never = ScrollInsetsIOS.Rows()
        never.adjustment = .never
        ScrollInsetsIOS.write(scroll, in: owner, terms: bar, rows: never)
        XCTAssertEqual([scroll.contentInset.top, scroll.adjustedContentInset.top], [band.top + 50, band.top + 50])
        XCTAssertEqual(scroll.contentOffset.y + scroll.adjustedContentInset.top, 0, "still at rest")
        // Scrolled 500 into the content, removing the bar keeps the content where it was
        scroll.contentOffset.y = 500 - scroll.adjustedContentInset.top
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: never)
        scroll.layoutIfNeeded()
        XCTAssertEqual(scroll.adjustedContentInset.top, band.top)
        XCTAssertEqual(scroll.contentOffset.y + scroll.adjustedContentInset.top, 500)
        // A negative inset inside the root brings the adjusted inset under UIKit's band, to the
        // reduced depth the boxes beside the scroller observe, at least 0 as the kernel gives it
        let reduced = max(0, band.top - 20)
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(reserved: [reduced, nil, nil, nil]), rows: .init())
        XCTAssertEqual(scroll.adjustedContentInset.top, reduced)
        // Ignoring the container region on the top takes UIKit's adjustment away there
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(container: [false, true, true, true]), rows: .init())
        XCTAssertEqual(scroll.adjustedContentInset.top, 0)
        // The keyboard's 328 covers the bottom band
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(keyboard: [0, 0, 328, 0]), rows: .init())
        XCTAssertEqual(scroll.adjustedContentInset.bottom, max(328, band.bottom))
    }

    /// The writer gives a scroll view back as its first write found it: insets, policies and the indicators' own safe area
    /// term, CSS `scrollTop` kept; and it claims the scroll view again with its next write.
    func testAReleaseGivesBackWhatTheFirstWriteFoundAndKeepsTheScrollTop() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        let (scroll, owner) = try scrollView(in: scene, content: 5000, ScrollView())
        let exact = try XCTUnwrap(scroll as? ScrollView)
        exact.contentInsetAdjustmentBehavior = .never
        exact.contentInset.top = 12
        exact.verticalScrollIndicatorInsets.right = 3
        exact.automaticallyAdjustsScrollIndicatorInsets = false
        exact.layoutIfNeeded()
        let found = ScrollInsetsIOS.Baseline(of: exact)
        exact.contentOffset.y = 500 - exact.adjustedContentInset.top
        let bar = ScrollInsetsIOS.Terms(reserved: [owner.safeAreaInsets.top + 50, nil, nil, nil])
        ScrollInsetsIOS.write(exact, in: owner, terms: bar, rows: .init())
        XCTAssertTrue(exact.writtenWhole)
        XCTAssertEqual(exact.adjustedContentInset.top, owner.safeAreaInsets.top + 50)
        ScrollInsetsIOS.release(exact)
        exact.layoutIfNeeded()
        XCTAssertFalse(exact.writtenWhole)
        XCTAssertNil(exact.rewrite)
        XCTAssertEqual(ScrollInsetsIOS.Baseline(of: exact), found, "what the first write found, the safe area's indicator term too")
        XCTAssertEqual(exact.contentOffset.y + exact.adjustedContentInset.top, 500, accuracy: 0.5, "CSS scrollTop is kept")
        ScrollInsetsIOS.release(exact)
        XCTAssertEqual(ScrollInsetsIOS.Baseline(of: exact), found, "a scroll view the writer does not hold is left alone")
        ScrollInsetsIOS.write(exact, in: owner, terms: bar, rows: .init())
        XCTAssertTrue(exact.writtenWhole, "the next write claims it again")
        XCTAssertEqual(exact.contentOffset.y + exact.adjustedContentInset.top, 500, accuracy: 0.5)
    }

    func testAScrollViewExactMadeNeverKeepsItsScrollTopAsUIKitBeginsToAdjust() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        // As Exact makes its scroll views, `never` with no inset, at rest and scrolled 500: the first
        // write turns UIKit's adjustment on, and the content stays where it was, after layout too
        for scrolled: CGFloat in [0, 500] {
            let (scroll, owner) = try scrollView(in: scene)
            scroll.contentInsetAdjustmentBehavior = .never
            scroll.contentOffset.y = scrolled
            ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
            scroll.layoutIfNeeded()
            XCTAssertEqual(scroll.contentOffset.y + scroll.adjustedContentInset.top, scrolled, accuracy: 0.5, "\(scrolled)")
            XCTAssertEqual(scroll.adjustedContentInset.top, owner.safeAreaInsets.top, "\(scrolled)")
        }
    }

    func testAWriteAfterTheBandOrTheContentMovesKeepsTheScrollTop() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        let (scroll, owner) = try scrollView(in: scene, content: 300)
        // Content shorter than the port, then grown past it, written each time
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
        scroll.contentSize.height = 5000
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
        scroll.layoutIfNeeded()
        XCTAssertEqual(scroll.contentOffset.y + scroll.adjustedContentInset.top, 0, accuracy: 0.5, "at rest as the content grows")
        XCTAssertEqual(scroll.adjustedContentInset.top, owner.safeAreaInsets.top, "the band once, as the content grows")
        // The owner's band grows by 30 before a layout, and the writer writes before one
        scroll.contentOffset.y = 500 - scroll.adjustedContentInset.top
        window?.rootViewController?.additionalSafeAreaInsets.top = 30
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
        scroll.layoutIfNeeded()
        XCTAssertEqual(scroll.contentOffset.y + scroll.adjustedContentInset.top, 500, accuracy: 0.5, "scrolled as the band grows")
        XCTAssertEqual(scroll.adjustedContentInset.top, owner.safeAreaInsets.top)
        // At rest under the grown band, the band shrinks back before a layout
        scroll.contentOffset.y = -scroll.adjustedContentInset.top
        window?.rootViewController?.additionalSafeAreaInsets.top = 0
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
        scroll.layoutIfNeeded()
        XCTAssertEqual(scroll.contentOffset.y + scroll.adjustedContentInset.top, 0, accuracy: 0.5, "at rest as the band shrinks")
    }

    func testAWriteAsTheBandAndATermMoveTogetherKeepsTheScrollTop() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        // At rest and scrolled 500, the owner's band grows by 30 and a 50-point bar arrives under
        // it, in one write before a layout
        for scrolled: CGFloat in [0, 500] {
            let (scroll, owner) = try scrollView(in: scene)
            ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
            scroll.contentOffset.y = scrolled - scroll.adjustedContentInset.top
            let band = owner.safeAreaInsets.top + 30
            window?.rootViewController?.additionalSafeAreaInsets.top = 30
            ScrollInsetsIOS.write(scroll, in: owner, terms: .init(reserved: [band + 50, nil, nil, nil]), rows: .init())
            scroll.layoutIfNeeded()
            XCTAssertEqual(scroll.adjustedContentInset.top, band + 50, "\(scrolled)")
            XCTAssertEqual(scroll.contentOffset.y + scroll.adjustedContentInset.top, scrolled, accuracy: 0.5, "\(scrolled)")
        }
    }

    func testTheKeptOffsetStaysInTheRange() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        let (scroll, owner) = try scrollView(in: scene)
        // At the end under the keyboard's 328, the keyboard goes: the content's end is the port's
        let keyboard = ScrollInsetsIOS.Terms(keyboard: [0, 0, 328, 0])
        ScrollInsetsIOS.write(scroll, in: owner, terms: keyboard, rows: .init())
        let end = { scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height }
        scroll.contentOffset.y = end()
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
        XCTAssertEqual(scroll.contentOffset.y, end(), accuracy: 0.5)
        // While the reader drags, the offset past the new range is UIKit's to bring back
        let (dragged, draggedOwner) = try scrollView(in: scene, Dragged())
        ScrollInsetsIOS.write(dragged, in: draggedOwner, terms: keyboard, rows: .init())
        dragged.contentOffset.y = dragged.contentSize.height + dragged.adjustedContentInset.bottom - dragged.bounds.height
        let held = dragged.contentOffset.y
        ScrollInsetsIOS.write(dragged, in: draggedOwner, terms: .init(), rows: .init())
        XCTAssertEqual(dragged.contentOffset.y, held, accuracy: 0.5)
    }

    func testTheSidesTakeTheOwnersSideBands() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        // The owner's view adds 44 on the left and 21 on the right: under `never` the writer writes
        // them, under `always` UIKit applies them; the adjusted insets agree
        let (scroll, owner) = try scrollView(in: scene)
        window?.rootViewController?.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: 44, bottom: 0, right: 21)
        owner.layoutIfNeeded()
        for adjustment in [UIScrollView.ContentInsetAdjustmentBehavior.never, .always] {
            var rows = ScrollInsetsIOS.Rows()
            rows.adjustment = adjustment
            ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: rows)
            XCTAssertEqual(scroll.adjustedContentInset.left, owner.safeAreaInsets.left, "\(adjustment.rawValue)")
            XCTAssertEqual(scroll.adjustedContentInset.right, owner.safeAreaInsets.right, "\(adjustment.rawValue)")
        }
    }

    func testAWriteWithinHalfAPixelLeavesTheScrollerAlone() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        let (scroll, owner) = try scrollView(in: scene)
        let bar = ScrollInsetsIOS.Terms(reserved: [owner.safeAreaInsets.top + 50, nil, nil, nil])
        ScrollInsetsIOS.write(scroll, in: owner, terms: bar, rows: .init())
        scroll.contentOffset.y = 300
        let written = scroll.contentInset
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(reserved: [owner.safeAreaInsets.top + 50.1, nil, nil, nil]), rows: .init())
        XCTAssertEqual(scroll.contentInset, written)
        XCTAssertEqual(scroll.contentOffset.y, 300)
    }

    func testAnOutsetScrollViewsBandIsReadFromItsOwnersSafeArea() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        // A box from the top band's inner side, or 100 below it, to the bottom band's, holding a
        // scroll view outset over the whole window, as reach outsets one: UIKit gives the scroll
        // view no band past its box, though it overlaps both bands, so the writer reads the overlap
        // from the owner's view, writes the bands, *P* being 0 there, and the adjusted insets are
        // the bands
        let (_, owner) = try scrollView(in: scene)
        let band = owner.safeAreaInsets
        XCTAssertGreaterThan(band.bottom, 0, "the device has a bottom band to outset into")
        for below: CGFloat in [0, 100] {
            let box = UIView(frame: CGRect(x: 0, y: band.top + below, width: owner.bounds.width,
                                           height: owner.bounds.height - band.top - below - band.bottom))
            owner.addSubview(box)
            let scroll = UIScrollView(frame: CGRect(x: 0, y: -(band.top + below), width: owner.bounds.width, height: owner.bounds.height))
            scroll.contentSize = CGSize(width: owner.bounds.width, height: 5000)
            box.addSubview(scroll)
            owner.layoutIfNeeded()
            XCTAssertEqual([scroll.safeAreaInsets.top, scroll.safeAreaInsets.bottom], [0, 0], "UIKit's, \(below) below")
            let read = ScrollInsetsIOS.band(of: scroll, in: owner)
            XCTAssertEqual([read[0], read[2]], [band.top, band.bottom], "\(below) below")
            ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
            XCTAssertEqual([scroll.contentInset.top, scroll.contentInset.bottom], [band.top, band.bottom], "\(below) below")
            XCTAssertEqual([scroll.adjustedContentInset.top, scroll.adjustedContentInset.bottom], [band.top, band.bottom], "\(below) below")
            box.removeFromSuperview()
        }
        // One that starts 20 above the owner's view reads the band's depth, no more
        let above = UIScrollView(frame: CGRect(x: 0, y: -20, width: owner.bounds.width, height: 300))
        owner.addSubview(above)
        XCTAssertEqual(ScrollInsetsIOS.band(of: above, in: owner)[0], band.top)
    }

    func testAnOutsetScrollViewsSideBandIsReadFromItsOwnersSafeArea() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        // A box between the side bands' inner sides holding a scroll view outset over the window's
        // width, on a device with a side band: UIKit gives it none of the band past its box there
        // either, and the writer reads the overlap from the owner's view
        let (_, owner) = try scrollView(in: scene)
        let band = owner.safeAreaInsets
        try XCTSkipIf(band.left + band.right < 1, "no side band on this device")
        let box = UIView(frame: CGRect(x: band.left, y: 0, width: owner.bounds.width - band.left - band.right, height: owner.bounds.height))
        owner.addSubview(box)
        let scroll = UIScrollView(frame: CGRect(x: -band.left, y: 0, width: owner.bounds.width, height: owner.bounds.height))
        scroll.contentSize = CGSize(width: owner.bounds.width, height: 5000)
        box.addSubview(scroll)
        owner.layoutIfNeeded()
        XCTAssertEqual([scroll.safeAreaInsets.left, scroll.safeAreaInsets.right], [0, 0], "UIKit's")
        let read = ScrollInsetsIOS.band(of: scroll, in: owner)
        XCTAssertEqual([read[3], read[1]], [band.left, band.right])
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
        XCTAssertEqual([scroll.adjustedContentInset.left, scroll.adjustedContentInset.right], [band.left, band.right])
    }

    func testAScaledScrollerTakesTheBandInItsOwnCoordinates() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        // D14: a scroller at half scale under its owner, top edges together, clears the owner's top
        // band with twice its depth in its own points, the insets it is written in
        let (_, owner) = try scrollView(in: scene)
        let band = owner.safeAreaInsets
        try XCTSkipIf(band.top < 1, "no top band on this device")
        let box = UIView(frame: CGRect(x: 0, y: 0, width: owner.bounds.width * 2, height: owner.bounds.height * 2))
        box.layer.anchorPoint = .zero
        box.transform = CGAffineTransform(scaleX: 0.5, y: 0.5)
        box.frame.origin = .zero
        owner.addSubview(box)
        let scroll = UIScrollView(frame: box.bounds)
        scroll.contentSize = CGSize(width: box.bounds.width, height: 10_000)
        box.addSubview(scroll)
        owner.layoutIfNeeded()
        XCTAssertEqual(ScrollInsetsIOS.band(of: scroll, in: owner)[0], band.top * 2, accuracy: 0.01)
        var never = ScrollInsetsIOS.Rows()
        never.adjustment = .never
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: never)
        XCTAssertEqual(scroll.contentInset.top, band.top * 2, accuracy: 0.01, "the owner's band, cleared on screen")
        let top = owner.convert(CGPoint(x: 0, y: scroll.contentOffset.y + scroll.adjustedContentInset.top), from: scroll).y
        XCTAssertEqual(top, band.top, accuracy: 0.01, "the inset ends at the band's inner edge on screen")
    }

    func testAScrollerInAnotherTakesNoneOfTheBandThatOneTook() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        // An inner scroll view at the top of an outer one's content, the outer scrolled 30 under
        // the band: the band does not reach the inner (`bandReaches`), so it takes none, whatever
        // UIKit or the overlap would give it
        let (outer, owner) = try scrollView(in: scene)
        ScrollInsetsIOS.write(outer, in: owner, terms: .init(), rows: .init())
        let inner = UIScrollView(frame: CGRect(x: 0, y: 0, width: outer.bounds.width, height: 200))
        inner.contentSize = CGSize(width: outer.bounds.width, height: 2000)
        outer.addSubview(inner)
        outer.contentOffset.y = 30 - outer.adjustedContentInset.top
        owner.layoutIfNeeded()
        ScrollInsetsIOS.write(inner, in: owner, terms: .init(bandReaches: [false, true, true, true]), rows: .init())
        XCTAssertEqual(inner.adjustedContentInset.top, 0)
    }

    func testAFollowerAtItsEndKeepsItAsTheWriterMovesItsInsets() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        // A list following its end, at its end as Exact made it, `never` with no inset: the first
        // write turns UIKit's adjustment on, and a later one raises a 50-point bar under the band
        // and the keyboard's 328 at once; it stays at its end through each
        let (scroll, owner) = try follower(in: scene)
        XCTAssertEqual(scroll.contentInsetAdjustmentBehavior, .never)
        let end = { scroll.end(under: scroll.adjustedContentInset) }
        scroll.contentOffset.y = end()
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
        scroll.layoutIfNeeded()
        XCTAssertNotEqual(scroll.adjustedContentInset, .zero, "UIKit's adjustment began")
        XCTAssertEqual([scroll.contentInset.top, scroll.contentInset.bottom], [0, 0], "UIKit's adjustment covers the scrolling axis's bands")
        XCTAssertEqual(scroll.contentOffset.y, end(), accuracy: 0.5, "as UIKit's adjustment begins")
        let bar = ScrollInsetsIOS.Terms(reserved: [owner.safeAreaInsets.top + 50, nil, nil, nil], keyboard: [0, 0, 328, 0])
        ScrollInsetsIOS.write(scroll, in: owner, terms: bar, rows: .init())
        scroll.layoutIfNeeded()
        XCTAssertEqual(scroll.contentOffset.y, end(), accuracy: 0.5, "as a bar and the keyboard rise")
    }

    func testAFollowerAtItsEndKeepsItAsItsOwnersBandGrows() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        // The owner's band grows by 30: the writer writes before a layout, as a commit can, then
        // UIKit's layout gives the list the grown band and the writer writes after it, as activation
        // does after each layout; the list is at its end, UIKit's adjustment holding the band
        let (scroll, owner) = try follower(in: scene)
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
        scroll.contentOffset.y = scroll.end(under: scroll.adjustedContentInset)
        window?.rootViewController?.additionalSafeAreaInsets.top = 30
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
        owner.layoutIfNeeded()
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
        XCTAssertEqual([scroll.adjustedContentInset.top, scroll.contentInset.top], [owner.safeAreaInsets.top, 0], "UIKit's adjustment holds the grown band")
        XCTAssertEqual(scroll.contentOffset.y, scroll.end(under: scroll.adjustedContentInset), accuracy: 0.5)
    }

    func testAFollowerShortOfItsEndKeepsItsScrollTop() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        // Under a 50-point bar, 40 above its end: one write drops the bar and raises the keyboard's
        // 328, and the list keeps its place, its own reaction leaving the writer's offset alone
        let (scroll, owner) = try follower(in: scene)
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(reserved: [owner.safeAreaInsets.top + 50, nil, nil, nil]), rows: .init())
        scroll.contentOffset.y = scroll.end(under: scroll.adjustedContentInset) - 40
        let top = scroll.contentOffset.y + scroll.adjustedContentInset.top
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(keyboard: [0, 0, 328, 0]), rows: .init())
        scroll.layoutIfNeeded()
        XCTAssertEqual(scroll.contentOffset.y + scroll.adjustedContentInset.top, top, accuracy: 0.5)
    }

    func testTheReactionsToAWriteSeeOnlyItsSettledInsets() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        // From `never` with a bar, the policy and the inset change in one write: a reaction held by
        // `SafeAreaSteps` runs once, after both
        let reacting = Reacting()
        let (scroll, owner) = try scrollView(in: scene, reacting)
        scroll.contentInsetAdjustmentBehavior = .never
        reacting.seen = []
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(reserved: [owner.safeAreaInsets.top + 50, nil, nil, nil]), rows: .init())
        XCTAssertEqual(reacting.seen, [scroll.adjustedContentInset])
    }

    /// LLP 1123 D15: a lent scroll view's layout is told the container clearance it may take, the
    /// writer takes what it cleared from the content inset, held to that allowance. The module's indicator settings
    /// apply while Exact needs no override, and the borrowed properties come back on release.
    func testALentScrollViewsLayoutTakesItsAllowanceAndItsPropertiesComeBack() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        let (scroll, owner) = try scrollView(in: scene)
        window?.rootViewController?.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: 84, bottom: 0, right: 0)
        owner.layoutIfNeeded()
        // The module's own settings, which the host borrows
        scroll.contentInset = UIEdgeInsets(top: 0, left: 0, bottom: 7, right: 0)
        scroll.contentInsetAdjustmentBehavior = .always
        let moduleIndicator = UIEdgeInsets(top: 0, left: 3, bottom: 0, right: 0)
        scroll.horizontalScrollIndicatorInsets = moduleIndicator
        scroll.automaticallyAdjustsScrollIndicatorInsets = false
        var allowed: [UIEdgeInsets] = [], clears: CGFloat = 20
        let lent = LentScrollIOS(view: scroll) { allowance in
            allowed.append(allowance)
            return UIEdgeInsets(top: 0, left: clears, bottom: 0, right: 0)
        }
        var rows = ScrollInsetsIOS.Rows()
        rows.adjustment = .never
        let band = owner.safeAreaInsets.left
        lent.write(in: owner, terms: .init(), rows: rows)
        XCTAssertEqual(allowed.last?.left, band, "its allowance is the container term")
        XCTAssertEqual(scroll.contentInset.left, band - 20, "the band less what its layout cleared")
        XCTAssertEqual(scroll.horizontalScrollIndicatorInsets, moduleIndicator)
        XCTAssertFalse(scroll.automaticallyAdjustsScrollIndicatorInsets)
        rows.horizontalIndicator[3] = 10
        lent.write(in: owner, terms: .init(), rows: rows)
        XCTAssertEqual(scroll.horizontalScrollIndicatorInsets.left, band + 10)
        rows.horizontalIndicator[3] = 0
        // A layout that says it cleared more than it may is held to its allowance
        clears = 500
        lent.write(in: owner, terms: .init(), rows: rows)
        XCTAssertEqual(scroll.contentInset.left, 0)
        XCTAssertEqual(scroll.horizontalScrollIndicatorInsets, moduleIndicator)
        // An edge it ignores gives its layout none to take
        lent.write(in: owner, terms: .init(container: [true, true, true, false]), rows: rows)
        XCTAssertEqual(allowed.last?.left, 0)
        lent.release()
        XCTAssertEqual(scroll.contentInset, UIEdgeInsets(top: 0, left: 0, bottom: 7, right: 0))
        XCTAssertEqual(scroll.contentInsetAdjustmentBehavior, .always)
        XCTAssertEqual(scroll.horizontalScrollIndicatorInsets, moduleIndicator)
        XCTAssertFalse(scroll.automaticallyAdjustsScrollIndicatorInsets)
    }

    /// LLP 1123 D15: a lent table takes the table rows its box says and keeps its module's choice for
    /// one it does not, a lent flow layout takes the section reference words it has and refuses the
    /// others, and what the host set is given back as the box stops saying it and on release.
    func testALentTableAndFlowLayoutTakeTheListRowsTheirBoxSays() {
        let table = UITableView(frame: .zero, style: .plain)
        // UIKit's defaults, which the rows' initial values name
        XCTAssertTrue(table.insetsContentViewsToSafeArea)
        XCTAssertFalse(table.cellLayoutMarginsFollowReadableWidth)
        table.cellLayoutMarginsFollowReadableWidth = true
        let lent = LentScrollIOS(view: table, layout: nil)
        XCTAssertEqual(lent.list(["list_insets_content_to_safe_area": .number(1)]), [])
        XCTAssertFalse(table.insetsContentViewsToSafeArea, "false")
        XCTAssertTrue(table.cellLayoutMarginsFollowReadableWidth, "the module's own where the box says nothing")
        lent.list(["list_cell_margins_follow_readable_width": .number(0)])
        XCTAssertTrue(table.insetsContentViewsToSafeArea, "given back as the box stops saying it")
        XCTAssertFalse(table.cellLayoutMarginsFollowReadableWidth)
        lent.release()
        XCTAssertTrue(table.cellLayoutMarginsFollowReadableWidth, "given back on release")

        let flow = UICollectionViewFlowLayout()
        let lentFlow = LentScrollIOS(view: UICollectionView(frame: .zero, collectionViewLayout: flow), layout: nil)
        XCTAssertEqual(lentFlow.list(["list_section_insets_reference": .string("safe-area")]), [])
        XCTAssertEqual(flow.sectionInsetReference, .fromSafeArea)
        XCTAssertEqual(lentFlow.list(["list_section_insets_reference": .string("readable-content")]), ["readable-content"])
        XCTAssertEqual(flow.sectionInsetReference, .fromContentInset, "a refused word is as unsaid")
        lentFlow.list(["list_section_insets_reference": .string("layout-margins")])
        lentFlow.release()
        XCTAssertEqual(flow.sectionInsetReference, .fromContentInset, "given back on release")

        // The module replaces the layout it holds: the first gets its own back and the second keeps its own
        let first = UICollectionViewFlowLayout(), second = UICollectionViewFlowLayout()
        second.sectionInsetReference = .fromLayoutMargins
        let collection = UICollectionView(frame: .zero, collectionViewLayout: first)
        let replaced = LentScrollIOS(view: collection, layout: nil)
        replaced.list(["list_section_insets_reference": .string("safe-area")])
        collection.collectionViewLayout = second
        replaced.release()
        XCTAssertEqual(first.sectionInsetReference, .fromContentInset, "the first layout's own")
        XCTAssertEqual(second.sectionInsetReference, .fromLayoutMargins, "the second layout's own")
    }

    func testAWriteOutOfAWindowWritesNothing() {
        let owner = UIView(frame: CGRect(x: 0, y: 0, width: 300, height: 600))
        let scroll = UIScrollView(frame: owner.bounds)
        owner.addSubview(scroll)
        var never = ScrollInsetsIOS.Rows()
        never.adjustment = .never
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(reserved: [112, nil, nil, nil]), rows: never)
        XCTAssertEqual(scroll.contentInsetAdjustmentBehavior, .automatic)
        XCTAssertEqual(scroll.contentInset, .zero)
        XCTAssertTrue(scroll.automaticallyAdjustsScrollIndicatorInsets)
    }

    /// LLP 1123 stage 5: an implicit host viewport stays unclaimed at rest, preserves top/side
    /// indicator clearance beyond the device band while claimed, routes pinned reveal room through
    /// D14's writer even when `documentNode != nil` (as on `RouteController.contentViewport`), adopts
    /// pre-claim legacy reveal room without polluting baseline, clears room on `release(writerHeld: false)`
    /// and detached re-entry without tearing down the claim, and restores UIKit's default indicator
    /// adjustment on zero release.
    func testImplicitKeyboardWriterAndRevealRoom() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "D14's writer requires a scene window") }
        let scroll = Viewport()
        let documentNode = NodeView(id: 99, kind: "view", presenter: Presenter())
        scroll.documentNode = documentNode
        scroll.contentInsetAdjustmentBehavior = .never
        let (_, owner) = try scrollView(in: scene, scroll)
        window?.rootViewController?.additionalSafeAreaInsets = UIEdgeInsets(top: 64, left: 20, bottom: 0, right: 0)
        owner.layoutIfNeeded()
        let topSafe = owner.safeAreaInsets.top
        #if EXACT_INSPECT
        ScrollInsetsIOS.foreignWrites = []
        #endif

        XCTAssertFalse(ScrollInsetsIOS.writeImplicitKeyboard(scroll, in: owner, amount: 0))
        XCTAssertFalse(scroll.writtenWhole, "unclaimed at rest")
        XCTAssertTrue(scroll.automaticallyAdjustsScrollIndicatorInsets)

        // Pre-claim legacy reveal room adopted cleanly before baseline snapshot (skipped if detached).
        let pinned = PinnedRoom()
        let detached = ScrollView()
        pinned.grow(detached, by: 25)
        pinned.adoptImplicit(detached, in: owner)
        XCTAssertEqual(detached.contentInset.bottom, 25, accuracy: 0.5, "detached adoptImplicit is a no-op")
        XCTAssertEqual(detached.implicitRevealRoom, 0, accuracy: 0.5)
        pinned.release()
        XCTAssertEqual(detached.contentInset.bottom, 0, accuracy: 0.5, "legacy release still unwinds detached room")

        pinned.grow(scroll, by: 30)
        XCTAssertEqual(scroll.contentInset.bottom, 30, accuracy: 0.5)
        pinned.adoptImplicit(scroll, in: owner)
        XCTAssertEqual(scroll.contentInset.bottom, 0, accuracy: 0.5, "baseline cleared before first claim")
        XCTAssertEqual(scroll.implicitRevealRoom, 30, accuracy: 0.5)

        XCTAssertTrue(ScrollInsetsIOS.writeImplicitKeyboard(scroll, in: owner, amount: 260))
        XCTAssertTrue(scroll.writtenWhole)
        XCTAssertFalse(scroll.automaticallyAdjustsScrollIndicatorInsets)
        XCTAssertEqual(scroll.contentInsetAdjustmentBehavior, .never)
        XCTAssertEqual(scroll.contentInset.bottom, 290, accuracy: 0.5, "keyboard + adopted reveal room")
        XCTAssertEqual(scroll.implicitPortInsets.bottom, 260, accuracy: 0.5, "reveal room excluded from alignment port")
        XCTAssertEqual(scroll.verticalScrollIndicatorInsets.top, topSafe, accuracy: 0.5,
                       "top indicator preserves bar/safe-area clearance beyond device band while claimed")
        XCTAssertEqual(scroll.verticalScrollIndicatorInsets.bottom, 260, accuracy: 0.5)

        // Additional reveal room on a Viewport with `documentNode != nil` goes through D14's writer.
        pinned.grow(scroll, by: 14)
        XCTAssertEqual(scroll.implicitRevealRoom, 44, accuracy: 0.5)
        XCTAssertEqual(scroll.contentInset.bottom, 304, accuracy: 0.5)
        XCTAssertEqual(scroll.implicitPortInsets.bottom, 260, accuracy: 0.5)

        // `release(writerHeld: false)` clears implicit viewport reveal rooms (undocked/clear keyboard).
        pinned.release(writerHeld: false)
        XCTAssertEqual(scroll.implicitRevealRoom, 0, accuracy: 0.5)
        XCTAssertEqual(scroll.contentInset.bottom, 260, accuracy: 0.5)

        // Detached release preserves the writer claim across offscreen layout and rewrites on ancestor re-entry.
        let holder = UIView(frame: owner.bounds)
        owner.addSubview(holder)
        holder.addSubview(scroll)
        scroll.frame = holder.bounds
        owner.layoutIfNeeded()
        pinned.grow(scroll, by: 24)
        XCTAssertEqual(scroll.contentInset.bottom, 284, accuracy: 0.5)
        holder.removeFromSuperview()
        pinned.release()
        XCTAssertEqual(scroll.implicitRevealRoom, 0, accuracy: 0.5)
        XCTAssertTrue(scroll.writtenWhole, "detachment does not tear down another controller's writer claim")
        scroll.layoutSubviews()
        owner.addSubview(holder)
        scroll.layoutIfNeeded()
        XCTAssertEqual(scroll.contentInset.bottom, 260, accuracy: 0.5, "ancestor window re-entry rewrites cleared reveal room")

        // A plain host-owned ScrollView (not a Viewport, `scrollingNode == nil`) also carries `implicitRevealRoom`.
        let plain = ScrollView(frame: owner.bounds)
        plain.contentSize = CGSize(width: owner.bounds.width, height: 2000)
        owner.addSubview(plain)
        XCTAssertTrue(ScrollInsetsIOS.writeImplicitKeyboard(plain, in: owner, amount: 180))
        pinned.grow(plain, by: 20)
        XCTAssertEqual(plain.contentInset.bottom, 200, accuracy: 0.5)
        pinned.release()
        XCTAssertEqual(plain.contentInset.bottom, 180, accuracy: 0.5)
        ScrollInsetsIOS.release(plain)
        plain.removeFromSuperview()

        // Dropping amount to 0 with no reveal room releases back to baseline (restoring indicator auto-adjustment).
        XCTAssertFalse(ScrollInsetsIOS.writeImplicitKeyboard(scroll, in: owner, amount: 0))
        XCTAssertFalse(scroll.writtenWhole)
        XCTAssertTrue(scroll.automaticallyAdjustsScrollIndicatorInsets, "default indicator adjustment restored at rest")
        XCTAssertEqual(scroll.contentInset, .zero)
        XCTAssertNil(scroll.rewrite)
        XCTAssertNil(scroll.rewriteApplied)
        #if EXACT_INSPECT
        XCTAssertEqual(ScrollInsetsIOS.foreignWrites, [], "every inset write came through D14's writer")
        #endif
    }

    func testRefreshControlRoomPreservedAcrossWritesAndUnwoundOnEnd() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        let scroll = ScrollView()
        let (_, owner) = try scrollView(in: scene, scroll)
        let root = try XCTUnwrap(window?.rootViewController)
        root.additionalSafeAreaInsets = UIEdgeInsets(top: 50, left: 0, bottom: 0, right: 0)
        owner.layoutIfNeeded()
        let baseTop = owner.safeAreaInsets.top
        XCTAssertGreaterThanOrEqual(baseTop, 50)

        let terms = ScrollInsetsIOS.Terms()
        let rows = ScrollInsetsIOS.Rows()
        XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: owner, terms: terms, rows: rows))
        XCTAssertEqual(scroll.adjustedContentInset.top, baseTop, accuracy: 0.5)
        let baseWrittenTop = try XCTUnwrap(scroll.written?.content.top)

        // Attach a refresh control and begin refreshing: UIKit adds spinner room (either in
        // `adjustedContentInset.top` above `safeAreaInsets.top` or in `contentInset.top`).
        let control = UIRefreshControl()
        scroll.refreshControl = control
        control.beginRefreshing()
        scroll.setContentOffset(CGPoint(x: 0, y: -scroll.adjustedContentInset.top - 60), animated: false)
        owner.layoutIfNeeded()
        let refreshRoom = scroll.adjustedContentInset.top - scroll.safeAreaInsets.top - baseWrittenTop
        XCTAssertGreaterThan(refreshRoom, 20, "UIRefreshControl holds visible spinner room while refreshing")

        // Repeated D14 writes while refreshing neither cancel nor double-count UIKit's refresh room.
        for extra in [CGFloat(0), 20, 0] {
            root.additionalSafeAreaInsets = UIEdgeInsets(top: 50 + extra, left: 0, bottom: 0, right: 0)
            owner.layoutIfNeeded()
            XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: owner, terms: terms, rows: rows))
            XCTAssertEqual(scroll.adjustedContentInset.top, owner.safeAreaInsets.top + refreshRoom, accuracy: 0.5,
                           "refresh room preserved without cancelling or double-counting (extra=\(extra))")
            XCTAssertEqual(scroll.written?.content.top ?? -1, baseWrittenTop, accuracy: 0.5,
                           "saved baseline excludes transient refresh room")
        }

        // Also test the `contentInset.top` refresh-room branch explicitly (e.g. outset scroll view
        // where UIKit shifts `contentInset.top` directly above `written.content.top`).
        scroll.contentInset.top = baseWrittenTop + 60
        XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: owner, terms: terms, rows: rows))
        XCTAssertEqual(scroll.contentInset.top, baseWrittenTop + 60, accuracy: 0.5,
                       "contentInset refresh room held across write without double-counting")
        XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: owner, terms: terms, rows: rows))
        XCTAssertEqual(scroll.contentInset.top, baseWrittenTop + 60, accuracy: 0.5,
                       "second write does not double-count contentInset refresh room")
        XCTAssertEqual(scroll.written?.content.top ?? -1, baseWrittenTop, accuracy: 0.5)

        // Ending refresh unwinds back to the resting safe-area inset on the next write.
        control.endRefreshing()
        XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: owner, terms: terms, rows: rows))
        XCTAssertEqual(scroll.adjustedContentInset.top, baseTop, accuracy: 0.5)

        // Unclamped branches (`container[0] == false` for transparent/ignored top, and `reserved[0] != nil`
        // for ancestor bars/reservations): while `UIRefreshControl` still holds spinner room in UIKit's
        // system adjustment — both while `isRefreshing == true` AND mid-collapse right after `endRefreshing()`
        // flips `isRefreshing` to `false` — D14's writer must NOT cancel the spinner room into a permanent
        // negative `contentInset.top`.
        let collapsing = CollapsingRefreshScroll()
        let (_, owner2) = try scrollView(in: scene, collapsing)
        let root2 = try XCTUnwrap(window?.rootViewController)
        root2.additionalSafeAreaInsets = UIEdgeInsets(top: 50, left: 0, bottom: 0, right: 0)
        owner2.layoutIfNeeded()
        let baseTop2 = owner2.safeAreaInsets.top
        let control2 = UIRefreshControl()
        collapsing.refreshControl = control2
        let ignoredTop = ScrollInsetsIOS.Terms(container: [false, true, true, true])
        XCTAssertTrue(ScrollInsetsIOS.write(collapsing, in: owner2, terms: ignoredTop, rows: rows))
        XCTAssertEqual(collapsing.contentInset.top, -baseTop2, accuracy: 0.5)

        // Simulate mid-collapse (`isRefreshing == false` while UIKit still holds 60pt in adjustedContentInset.top).
        collapsing.residualRefreshTop = 60
        XCTAssertFalse(control2.isRefreshing)
        XCTAssertTrue(ScrollInsetsIOS.write(collapsing, in: owner2, terms: ignoredTop, rows: rows))
        XCTAssertEqual(collapsing.contentInset.top, -baseTop2, accuracy: 0.5,
                       "unclamped ignored-top write during refresh collapse must not cancel residual refresh room")

        let reservedTop = ScrollInsetsIOS.Terms(reserved: [baseTop2 + 40, nil, nil, nil])
        XCTAssertTrue(ScrollInsetsIOS.write(collapsing, in: owner2, terms: reservedTop, rows: rows))
        XCTAssertEqual(collapsing.contentInset.top, 40, accuracy: 0.5,
                       "unclamped reserved-top write during refresh collapse must not cancel residual refresh room")

        // Once collapse completes (`residualRefreshTop == 0`), contentInset stays exact with no negative stickiness.
        collapsing.residualRefreshTop = 0
        XCTAssertEqual(collapsing.adjustedContentInset.top, baseTop2 + 40, accuracy: 0.5)
    }

    /// A purely additive `bandExtra` term (such as a 58-point bar stacked under a hiding navigation bar) keeps
    /// `contentInset.top` constant across every live UIKit band value without waiting for an async kernel layout,
    /// while `inlineTitleDepth` still sets the indicator baseline cleanly.
    func testBandExtraKeepsContentInsetConstantAcrossLiveBandCollapse() {
        let rows = ScrollInsetsIOS.Rows()
        let terms = ScrollInsetsIOS.Terms(reserved: [140, nil, nil, nil], bandExtra: [58, nil, nil, nil])
        // Hiding navigation bar (82 -> 55 -> 24): contentInset.top stays constant 58 while indicator follows live occupied.
        for bandTop: CGFloat in [82, 55, 24] {
            let band: [CGFloat] = [bandTop, 0, 34, 0]
            let result = ScrollInsetsIOS.insets(terms: terms, rows: rows, band: band, platform: band,
                                                device: [24, 0, 34, 0])
            XCTAssertEqual(result.content.top, 58, accuracy: 0.01, "contentInset.top stays constant at bandTop=\(bandTop)")
            XCTAssertEqual(result.verticalIndicator.top, bandTop + 58, accuracy: 0.01, "indicator tracks live bar + bandExtra")
        }
        // Collapsing large title (134 -> 108 -> 82) with inline title depth 82: indicator pins to inline + bandExtra (140).
        for bandTop: CGFloat in [134, 108, 82] {
            let band: [CGFloat] = [bandTop, 0, 34, 0]
            let result = ScrollInsetsIOS.insets(terms: terms, rows: rows, band: band, platform: band,
                                                device: [24, 0, 34, 0], title: 82)
            XCTAssertEqual(result.content.top, 58, accuracy: 0.01, "contentInset.top stays constant during large-title collapse")
            XCTAssertEqual(result.verticalIndicator.top, 140, accuracy: 0.01, "title indicator baseline tracks inline + bandExtra")
        }
    }

    /// During an active drag (`free == true`), `restoreScrollOffset` leaves `contentOffset` untouched when the
    /// scrollport's screen origin did not move (e.g. Duo nav bar hide) and shifts it by the exact screen-origin delta
    /// when the scrollport itself moves on screen so content stays glued under the finger.
    func testFreeLiveDragMovePreservesVisualPositionAcrossFixedAndShiftedScrollport() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "scrollport screen origin requires a window") }
        let p = Presenter()
        presenter = p
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 320, height: 600)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        p.viewport.frame = root.view.bounds
        root.view.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 82.0, "w": 320.0, "h": 518.0],
            ["op": "content", "id": 1, "w": 320.0, "h": 3000.0],
        ]))
        let node = try XCTUnwrap(p.views[1])
        let dragged = Dragged(frame: node.laidOutBox)
        dragged.contentSize = CGSize(width: 320, height: 3000)
        dragged.contentOffset = CGPoint(x: 0, y: 200)
        node.addSubview(dragged)
        root.view.layoutIfNeeded()

        // Case 1: scrollport screen origin stays fixed (reach shrinks top by 58 while node frame moves up by 58,
        // as on Duo nav bar hide) -> contentOffset stays untouched (no ±58 pt snag/jump).
        node.setReach(UIEdgeInsets(top: 82, left: 0, bottom: 0, right: 0))
        dragged.frame = node.scrollFrame
        dragged.contentOffset = CGPoint(x: 0, y: 200)
        let beforeFixed = NodeView.scrollScreenOrigin(dragged)
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0.0, "y": 24.0, "w": 320.0, "h": 576.0]]))
        node.setReach(UIEdgeInsets(top: 24, left: 0, bottom: 0, right: 0))
        dragged.frame = node.scrollFrame
        node.restoreScrollOffset(dragged, top: 282, left: 0,
                                 beforeOffset: CGPoint(x: 0, y: 200), beforeScreenOrigin: beforeFixed, free: (false, true))
        XCTAssertEqual(dragged.contentOffset.y, 200, accuracy: 0.5, "fixed screen origin produces zero offset jump mid-drag")

        // Case 2: scrollport screen origin shifts up by 58 pt (from y=82 to y=24) -> offset shifts by -58 so
        // the document point at the finger stays at the same window y.
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0.0, "y": 82.0, "w": 320.0, "h": 518.0]]))
        node.setReach(.zero)
        dragged.frame = node.scrollFrame
        dragged.contentOffset = CGPoint(x: 0, y: 200)
        let beforeShifted = NodeView.scrollScreenOrigin(dragged)
        node.setReach(UIEdgeInsets(top: 58, left: 0, bottom: 0, right: 0))
        dragged.frame = node.scrollFrame
        node.restoreScrollOffset(dragged, top: 200, left: 0,
                                 beforeOffset: CGPoint(x: 0, y: 200), beforeScreenOrigin: beforeShifted, free: (false, true))
        XCTAssertEqual(dragged.contentOffset.y, 142, accuracy: 0.5, "shifted screen origin compensates by exact delta")
    }

    /// While UIKit drives a scroll (`isTracking` or `isDecelerating`), `ScrollInsetsIOS.write`,
    /// `ScrollInsetsIOS.release`, and `restoreScrollOffset` keep the physical scroll position
    /// (never shifting by inset deltas or clamping rubber-band overscroll) and do not quantize
    /// or rewrite fractional deceleration offsets when insets and scrollport origin are unchanged.
    func testFreeScrollWriteAndRestorePreserveFractionalOffsetWithoutQuantizing() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "insets write requires a window") }
        let scroll = RecordingDeceleratingScroll()
        let (_, owner) = try scrollView(in: scene, scroll)
        let scale = max(1, scroll.traitCollection.displayScale)
        let aligned = PixelGrid.round(142.4, scale: scale)
        scroll.contentOffset = CGPoint(x: 0, y: aligned)

        let terms = ScrollInsetsIOS.Terms()
        var rows = ScrollInsetsIOS.Rows()
        rows.authored = [12, 0, 0, 0]
        XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: owner, terms: terms, rows: rows))
        XCTAssertEqual(scroll.contentOffset.y, aligned, accuracy: 0.001, "write keeps physical deceleration offset across inset change")

        // Preserve exact fractional offset when insets are unchanged
        let fractional: CGFloat = 142.41
        scroll.bounds.origin = CGPoint(x: 0, y: fractional)
        scroll.offsetWrites = 0
        XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: owner, terms: terms, rows: rows))
        XCTAssertEqual(scroll.contentOffset.y, fractional, accuracy: 0.001, "steady-state write preserves fractional deceleration offset")
        XCTAssertEqual(scroll.offsetWrites, 0, "steady-state write does not rewrite deceleration offset")

        let beforeOrigin = NodeView.scrollScreenOrigin(scroll)
        let p = Presenter()
        presenter = p
        let node = NodeView(id: 1, kind: "view", presenter: p)
        scroll.offsetWrites = 0
        node.restoreScrollOffset(scroll, top: fractional, left: 0,
                                 beforeOffset: CGPoint(x: 0, y: fractional), beforeScreenOrigin: beforeOrigin, free: (false, true))
        XCTAssertEqual(scroll.contentOffset.y, fractional, accuracy: 0.001, "restoreScrollOffset preserves fractional offset")
        XCTAssertEqual(scroll.offsetWrites, 0, "restoreScrollOffset skips write when screen origin is unchanged")

        // Preserve negative rubber-band overscroll across inset changes without clamping
        scroll.contentOffset = CGPoint(x: 0, y: -35)
        rows.authored = [24, 0, 0, 0]
        XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: owner, terms: terms, rows: rows))
        XCTAssertEqual(scroll.contentOffset.y, -35, accuracy: 0.001, "write preserves rubber-band overscroll")

        scroll.contentOffset = CGPoint(x: 0, y: aligned)
        ScrollInsetsIOS.release(scroll)
        XCTAssertEqual(scroll.contentOffset.y, aligned, accuracy: 0.001, "release keeps physical deceleration offset")
    }

    /// `ScrollView.settlePort()` keeps a scroller resting at its vertical start pinned to `-now.top`
    /// when a bar inset grows, never yanks a scrolled list back to the top when safe areas change,
    /// and `UIScrollView.scrollsItself` covers zoom gestures and zoom bounce.
    func testSettlePortTracksStartRestExplicitlyAndScrollsItselfCoversZoom() throws {
        guard #available(iOS 17.4, tvOS 17.4, *) else { throw XCTSkip("start-keeping requires iOS 17.4+") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "insets settlement requires a window") }
        final class ZoomingScroll: ScrollView {
            var fakeZooming = false, fakeZoomBouncing = false
            override var isZooming: Bool { fakeZooming }
            override var isZoomBouncing: Bool { fakeZoomBouncing }
        }
        let scroll = ZoomingScroll()
        scroll.scrollsY = true
        scroll.contentInsetAdjustmentBehavior = .never
        let (_, owner) = try scrollView(in: scene, scroll)
        scroll.contentInset = UIEdgeInsets(top: 60, left: 0, bottom: 0, right: 0)
        scroll.contentOffset = CGPoint(x: 0, y: -60)
        scroll.kept(under: scroll.adjustedContentInset)

        // At rest at start: growing top inset moves offset to `-96`
        scroll.contentInset = UIEdgeInsets(top: 96, left: 0, bottom: 0, right: 0)
        owner.layoutIfNeeded()
        XCTAssertEqual(scroll.contentOffset.y, -96, accuracy: 0.5, "start rest follows growing top inset")

        // Scrolled away from start: changing top inset never yanks offset back to start
        scroll.contentOffset = CGPoint(x: 0, y: 120)
        scroll.contentInset = UIEdgeInsets(top: 44, left: 0, bottom: 0, right: 0)
        owner.layoutIfNeeded()
        XCTAssertEqual(scroll.contentOffset.y, 120, accuracy: 0.5, "scrolled list is never yanked back to top")

        // Zoom and zoom-bounce states report `scrollsItself == true`
        XCTAssertFalse(scroll.scrollsItself)
        scroll.fakeZooming = true
        XCTAssertTrue(scroll.scrollsItself)
        scroll.fakeZooming = false
        scroll.fakeZoomBouncing = true
        XCTAssertTrue(scroll.scrollsItself)
    }

    /// A cross-passing vertical scroller clears side bands through its content view's bounds origin
    /// rather than horizontal `contentInset` + `contentOffset.x`, so UIKit propagates side safe
    /// areas natively to nested horizontal strips while headings and cards stay at their visible
    /// window coordinates across fold/unfold, vertical top-bar changes do not rewrite nested
    /// strips, and `scroll-inset-adjustment: always` keeps horizontal content insets.
    func testCrossAxisVerticalScrollerClearsSideBandInLayoutAndPropagatesNativeSafeAreaToNestedStrips() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "cross-axis layout clearance requires a window") }
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 928, height: 844)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        root.view.layoutIfNeeded()
        let base = root.view.safeAreaInsets
        let targetTop: CGFloat = 96, targetBottom: CGFloat = 34, side: CGFloat = 320
        root.additionalSafeAreaInsets = UIEdgeInsets(
            top: max(0, targetTop - base.top), left: max(0, side - base.left),
            bottom: max(0, targetBottom - base.bottom), right: 0
        )
        root.view.layoutIfNeeded()
        let safeMinX = root.view.safeAreaInsets.left
        let safeMaxX = root.view.safeAreaInsets.right
        let safeTop = root.view.safeAreaInsets.top
        let safeBottom = root.view.safeAreaInsets.bottom
        XCTAssertEqual(safeMinX, side, accuracy: 0.5)

        let p = Presenter()
        presenter = p
        p.viewport.frame = root.view.bounds
        root.view.addSubview(p.viewport)

        let openW = root.view.bounds.width - safeMinX - safeMaxX
        let openH = root.view.bounds.height - safeTop - safeBottom
        func outerTerms(_ reachLeft: CGFloat, _ reachRight: CGFloat, _ top: CGFloat, _ bottom: CGFloat) -> [String: Any] {
            [
                "reach": [Double(top), Double(reachRight), Double(bottom), Double(reachLeft)],
                "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
                "crossAxisX": true,
            ]
        }
        func stripTerms(_ reachLeft: CGFloat, _ reachRight: CGFloat) -> [String: Any] {
            [
                "reach": [0, Double(reachRight), 0, Double(reachLeft)],
                "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0],
                "bandReaches": [false, true, false, true],
                "container": [true, true, true, true],
                "crossAxisX": false,
            ]
        }

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["scroll"], "style": ["overflow_y": "scroll", "overflow_x": "hidden"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "column"], "style": [:]],
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "heading"], "style": [:]],
            ["op": "create", "id": 4, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 5, "kind": "view", "props": ["id": "one-card"], "style": [:]],
            ["op": "create", "id": 6, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 7, "kind": "view", "props": ["id": "resting-card"], "style": [:]],
            ["op": "create", "id": 8, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 9, "kind": "view", "props": ["id": "scrolled-card"], "style": [:]],
            ["op": "create", "id": 10, "kind": "view", "style": ["background_color": [255, 0, 0, 255]]],
            ["op": "create", "id": 11, "kind": "view", "style": ["background_color": [0, 122, 255, 255], "written": ["background_color"]]],
            ["op": "children", "id": 1, "ids": [2, 10]],
            ["op": "children", "id": 2, "ids": [3, 4, 6, 8, 11]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "children", "id": 6, "ids": [7]],
            ["op": "children", "id": 8, "ids": [9]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": Double(safeMinX), "y": Double(safeTop), "w": Double(openW), "h": Double(openH)],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": Double(openW), "h": 1400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": Double(openW), "h": 30.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 44.0, "w": Double(openW), "h": 220.0],
            ["op": "frame", "id": 5, "x": 28.0, "y": 0.0, "w": 240.0, "h": 220.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 280.0, "w": Double(openW), "h": 220.0],
            ["op": "frame", "id": 7, "x": 28.0, "y": 0.0, "w": 240.0, "h": 220.0],
            ["op": "frame", "id": 8, "x": 0.0, "y": 516.0, "w": Double(openW), "h": 220.0],
            ["op": "frame", "id": 9, "x": 28.0, "y": 0.0, "w": 240.0, "h": 220.0],
            ["op": "frame", "id": 10, "x": 12.0, "y": 760.0, "w": 200.0, "h": 24.0],
            ["op": "frame", "id": 11, "x": 16.0, "y": 740.0, "w": 180.0, "h": 20.0],
            ["op": "content", "id": 1, "w": Double(openW), "h": 1400.0],
            ["op": "content", "id": 4, "w": 268.0, "h": 220.0],
            ["op": "content", "id": 6, "w": 1100.0, "h": 220.0],
            ["op": "content", "id": 8, "w": 1100.0, "h": 220.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": outerTerms(safeMinX, safeMaxX, safeTop, safeBottom)],
            ["op": "scrollTerms", "id": 4, "scrollTerms": stripTerms(safeMinX, safeMaxX)],
            ["op": "scrollTerms", "id": 6, "scrollTerms": stripTerms(safeMinX, safeMaxX)],
            ["op": "scrollTerms", "id": 8, "scrollTerms": stripTerms(safeMinX, safeMaxX)],
        ]))
        root.view.layoutIfNeeded()

        let outer = try XCTUnwrap(p.views[1]?.scroll)
        let heading = try XCTUnwrap(p.views[3])
        let oneCardScroll = try XCTUnwrap(p.views[4]?.scroll)
        let oneCard = try XCTUnwrap(p.views[5])
        let restingScroll = try XCTUnwrap(p.views[6]?.scroll)
        let restingCard = try XCTUnwrap(p.views[7])
        let scrolledScroll = try XCTUnwrap(p.views[8]?.scroll)
        let scrolledCard = try XCTUnwrap(p.views[9])

        // Scroll strip 8 by 100 CSS px
        scrolledScroll.contentOffset.x = 100 - scrolledScroll.adjustedContentInset.left
        root.view.layoutIfNeeded()

        func winX(_ v: UIView) -> CGFloat { v.convert(v.bounds, to: window).minX }

        XCTAssertEqual(outer.contentOffset.x, 0, accuracy: 0.5, "cross-passing vertical scroll keeps contentOffset.x at 0")
        XCTAssertEqual(outer.contentInset.left, 0, accuracy: 0.5, "cross-passing vertical scroll clears side band in layout, not contentInset")
        XCTAssertEqual(oneCardScroll.safeAreaInsets.left, safeMinX, accuracy: 0.5, "UIKit natively propagates side safe area to 1-card strip")
        XCTAssertEqual(restingScroll.safeAreaInsets.left, safeMinX, accuracy: 0.5, "UIKit natively propagates side safe area to 3-card strip")
        XCTAssertEqual(scrolledScroll.safeAreaInsets.left, safeMinX, accuracy: 0.5, "UIKit natively propagates side safe area to scrolled strip")
        XCTAssertEqual(winX(heading), safeMinX, accuracy: 0.5, "non-scrolling heading sits at safeMinX")
        XCTAssertEqual(winX(oneCard), safeMinX + 28, accuracy: 0.5, "1-card strip card sits at safeMinX + 28")
        XCTAssertEqual(winX(restingCard), safeMinX + 28, accuracy: 0.5, "resting 3-card strip card sits at safeMinX + 28")
        XCTAssertEqual(winX(scrolledCard), safeMinX + 28 - 100, accuracy: 0.5, "scrolled 3-card strip card sits at safeMinX + 28 - scrollLeft")
        let directChild = try XCTUnwrap(p.views[10])
        XCTAssertEqual(winX(directChild), safeMinX + 12, accuracy: 0.5, "direct non-reached child in ScrollContent clears side band")
        let column = try XCTUnwrap(p.views[2])
        let flatLeaf = try XCTUnwrap(p.flats.leaves[11])
        let flatWinX = column.layer.convert(flatLeaf.frame, to: window.layer).minX
        XCTAssertEqual(flatWinX, safeMinX + 16, accuracy: 0.5, "flat leaf inside covered column clears side band")

        // Vertical top-bar height change (`96 -> 44`) does not trigger rewrites on nested horizontal strips
        var nestedRewrites = 0
        let originalRewrite = oneCardScroll.rewrite
        oneCardScroll.rewrite = { nestedRewrites += 1; originalRewrite?() }
        root.additionalSafeAreaInsets.top = max(0, 44 - base.top)
        root.view.layoutIfNeeded()
        XCTAssertEqual(nestedRewrites, 0, "vertical bar collapse does not rewrite nested horizontal strips")
        oneCardScroll.rewrite = originalRewrite

        // Fold (`left: 320 -> 0`) and re-unfold (`0 -> 320`) keep every visible coordinate aligned
        let foldedW: CGFloat = 390
        window.frame = CGRect(x: 0, y: 0, width: foldedW, height: 844)
        p.viewport.frame = root.view.bounds
        root.additionalSafeAreaInsets = UIEdgeInsets(top: max(0, targetTop - base.top), left: 0, bottom: max(0, targetBottom - base.bottom), right: 0)
        root.view.layoutIfNeeded()
        let foldSafeX = root.view.safeAreaInsets.left
        let foldSafeMaxX = root.view.safeAreaInsets.right
        let foldOpenW = foldedW - foldSafeX - foldSafeMaxX
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": Double(foldSafeX), "y": Double(safeTop), "w": Double(foldOpenW), "h": Double(openH)],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": Double(foldOpenW), "h": 1400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": Double(foldOpenW), "h": 30.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 44.0, "w": Double(foldOpenW), "h": 220.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 280.0, "w": Double(foldOpenW), "h": 220.0],
            ["op": "frame", "id": 8, "x": 0.0, "y": 516.0, "w": Double(foldOpenW), "h": 220.0],
            ["op": "content", "id": 1, "w": Double(foldOpenW), "h": 1400.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": outerTerms(foldSafeX, foldSafeMaxX, safeTop, safeBottom)],
            ["op": "scrollTerms", "id": 4, "scrollTerms": stripTerms(foldSafeX, foldSafeMaxX)],
            ["op": "scrollTerms", "id": 6, "scrollTerms": stripTerms(foldSafeX, foldSafeMaxX)],
            ["op": "scrollTerms", "id": 8, "scrollTerms": stripTerms(foldSafeX, foldSafeMaxX)],
        ]))
        root.view.layoutIfNeeded()
        XCTAssertEqual(winX(heading), foldSafeX, accuracy: 0.5, "folded heading sits at safeMinX")
        XCTAssertEqual(winX(oneCard), foldSafeX + 28, accuracy: 0.5, "folded 1-card sits at safeMinX + 28")
        XCTAssertEqual(winX(restingCard), foldSafeX + 28, accuracy: 0.5, "folded resting 3-card sits at safeMinX + 28")
        XCTAssertEqual(winX(scrolledCard), foldSafeX + 28 - 100, accuracy: 0.5, "folded scrolled 3-card preserves scrollLeft")

        // Unfold back to 928 with side band 320
        window.frame = CGRect(x: 0, y: 0, width: 928, height: 844)
        p.viewport.frame = root.view.bounds
        root.additionalSafeAreaInsets = UIEdgeInsets(top: max(0, targetTop - base.top), left: max(0, side - base.left), bottom: max(0, targetBottom - base.bottom), right: 0)
        root.view.layoutIfNeeded()
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": Double(safeMinX), "y": Double(safeTop), "w": Double(openW), "h": Double(openH)],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": Double(openW), "h": 1400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": Double(openW), "h": 30.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 44.0, "w": Double(openW), "h": 220.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 280.0, "w": Double(openW), "h": 220.0],
            ["op": "frame", "id": 8, "x": 0.0, "y": 516.0, "w": Double(openW), "h": 220.0],
            ["op": "content", "id": 1, "w": Double(openW), "h": 1400.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": outerTerms(safeMinX, safeMaxX, safeTop, safeBottom)],
            ["op": "scrollTerms", "id": 4, "scrollTerms": stripTerms(safeMinX, safeMaxX)],
            ["op": "scrollTerms", "id": 6, "scrollTerms": stripTerms(safeMinX, safeMaxX)],
            ["op": "scrollTerms", "id": 8, "scrollTerms": stripTerms(safeMinX, safeMaxX)],
        ]))
        root.view.layoutIfNeeded()
        XCTAssertEqual(winX(heading), safeMinX, accuracy: 0.5, "re-unfolded heading sits at safeMinX")
        XCTAssertEqual(winX(oneCard), safeMinX + 28, accuracy: 0.5, "re-unfolded 1-card sits at safeMinX + 28")
        XCTAssertEqual(winX(restingCard), safeMinX + 28, accuracy: 0.5, "re-unfolded resting 3-card sits at safeMinX + 28")
        XCTAssertEqual(winX(scrolledCard), safeMinX + 28 - 100, accuracy: 0.5, "re-unfolded scrolled 3-card preserves scrollLeft")

        // Explicit `-exact-scroll-inset-adjustment: always` opts out of layout clearance, refits width,
        // keeps zero horizontal range and CSS `scrollWidth == openW`, and round-trips back to `automatic`.
        let outerNode = try XCTUnwrap(p.views[1])
        var alwaysTerms = outerTerms(safeMinX, safeMaxX, safeTop, safeBottom)
        alwaysTerms["crossAxisX"] = false // as the kernel gives an `always` scroller
        p.apply(wireBatch([
            ["op": "style", "id": 1, "style": ["overflow_y": "scroll", "overflow_x": "hidden", "scroll_inset_adjustment": "always"]],
            ["op": "scrollTerms", "id": 1, "scrollTerms": alwaysTerms],
        ]))
        root.view.layoutIfNeeded()
        XCTAssertFalse(outer.crossAxisX, "scroll-inset-adjustment: always disables crossAxisX layout clearance")
        XCTAssertEqual(outer.adjustedContentInset.left, safeMinX, accuracy: 0.5)
        XCTAssertEqual(outer.contentSize.width, openW, accuracy: 0.5, "leaving crossAxisX refits contentSize.width to cleared port")
        XCTAssertLessThanOrEqual(outer.contentSize.width + outer.adjustedContentInset.left + outer.adjustedContentInset.right, outer.bounds.width + 0.5, "no phantom horizontal scroll range under always")
        outerNode.lastScrollEvent = []; outerNode.sendScrollEvent()
        XCTAssertEqual(outerNode.lastScrollEvent[2], Double(openW), accuracy: 0.5, "scrollWidth equals cleared port under always")
        XCTAssertEqual(winX(heading), safeMinX, accuracy: 0.5, "heading still clears side band under always adjustment")
        p.apply(wireBatch([
            ["op": "style", "id": 1, "style": ["overflow_y": "scroll", "overflow_x": "hidden", "scroll_inset_adjustment": "automatic"]],
            ["op": "scrollTerms", "id": 1, "scrollTerms": outerTerms(safeMinX, safeMaxX, safeTop, safeBottom)],
        ]))
        root.view.layoutIfNeeded()
        XCTAssertTrue(outer.crossAxisX, "returning to automatic restores crossAxisX")
        XCTAssertEqual(outer.contentSize.width, outer.bounds.width, accuracy: 0.5, "re-entering crossAxisX refits contentSize.width to bounds.width")
        XCTAssertLessThanOrEqual(outer.contentSize.width + outer.adjustedContentInset.left + outer.adjustedContentInset.right, outer.bounds.width + 0.5, "no phantom horizontal scroll range after round-trip")
        outerNode.lastScrollEvent = []; outerNode.sendScrollEvent()
        XCTAssertEqual(outerNode.lastScrollEvent[2], Double(openW), accuracy: 0.5, "scrollWidth equals cleared port after round-trip")
        XCTAssertEqual(winX(heading), safeMinX, accuracy: 0.5, "heading still clears side band after round-trip")
    }

    /// `ScrollInsetsIOS.write` clamps a stray out-of-bounds offset even when adjusted insets did not change,
    /// clamping only the out-of-bounds axis so active `scrollsToTop` on `GroupedCollectionView` and active
    /// `UIRefreshControl` holds on Y are preserved even while stray X is clamped.
    func testWriterClampsStrayOffsetAndPreservesGroupedScrollToTopAndRefreshHolds() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "insets write requires a window") }
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 928, height: 600)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        let side: CGFloat = 320
        root.additionalSafeAreaInsets = UIEdgeInsets(top: 60, left: side, bottom: 0, right: 0)
        root.view.layoutIfNeeded()
        let safeMinX = root.view.safeAreaInsets.left
        let safeMaxX = root.view.safeAreaInsets.right
        let openW = root.view.bounds.width - safeMinX - safeMaxX

        let p = Presenter()
        presenter = p
        p.viewport.frame = root.view.bounds
        root.view.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "one-card"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": Double(safeMinX), "y": 60.0, "w": Double(openW), "h": 180.0],
            ["op": "frame", "id": 2, "x": 28.0, "y": 0.0, "w": 240.0, "h": 180.0],
            ["op": "content", "id": 1, "w": 268.0, "h": 180.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": [
                "reach": [0, Double(safeMaxX), 0, Double(safeMinX)],
                "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0],
                "bandReaches": [false, true, false, true],
                "container": [true, true, true, true],
            ]],
        ]))
        root.view.layoutIfNeeded()

        let stripNode = try XCTUnwrap(p.views[1])
        let stripSV = try XCTUnwrap(stripNode.scroll)
        let card = try XCTUnwrap(p.views[2])
        func winX(_ v: UIView) -> CGFloat { v.convert(v.bounds, to: window).minX }

        // Force a stray out-of-bounds offset (`0` when range is `[-320, -320]`): card sits 320 pt under the sidebar.
        stripSV.bounds.origin.x = 0
        XCTAssertEqual(winX(card), 28, accuracy: 0.5)
        // Re-writing unchanged terms (`before == now`) must still clamp X and put the card back at `safeMinX + 28`,
        // and nothing keeps the stray offset: a range that grows later leaves the card at its start.
        XCTAssertTrue(stripNode.writeTerms())
        XCTAssertEqual(winX(card), safeMinX + 28, accuracy: 0.5, "writer clamps stray out-of-bounds X even when insets did not change")
        p.apply(wireBatch([["op": "frame", "id": 1, "x": Double(safeMinX), "y": 60.0, "w": 150.0, "h": 180.0]]))
        root.view.layoutIfNeeded()
        XCTAssertGreaterThan(stripSV.contentSize.width + stripSV.adjustedContentInset.right - stripSV.bounds.width,
                             -stripSV.adjustedContentInset.left + 10, "the range grows")
        XCTAssertEqual(winX(card), safeMinX + 28, accuracy: 0.5, "a range that grows after the correction leaves the card at its start")

        // GroupedCollectionView under `scrollsToTop()` (`toTopBegan != nil`) keeps its Y hold while stray X clamps.
        let groupedNode = NodeView(id: 90, kind: "list", presenter: p)
        groupedNode.frame = CGRect(x: 0, y: 0, width: 320, height: 500)
        root.view.addSubview(groupedNode)
        let layout = UICollectionViewFlowLayout()
        layout.itemSize = CGSize(width: 320, height: 44)
        let grouped = GroupedCollectionView(frame: groupedNode.bounds, collectionViewLayout: layout)
        grouped.listNode = groupedNode
        groupedNode.addSubview(grouped)
        groupedNode.mountNativeScrollView(grouped)
        grouped.contentSize = CGSize(width: 320, height: 2000)
        root.view.layoutIfNeeded()
        var groupedRows = ScrollInsetsIOS.Rows()
        groupedRows.adjustment = .never
        let groupedTerms = ScrollInsetsIOS.Terms(reach: [0, 0, 0, 0], reserved: [60, nil, 0, 0],
                                                 keyboard: [0, 0, 0, 0], bandReaches: [false, false, false, false],
                                                 container: [true, false, false, false])
        XCTAssertTrue(ScrollInsetsIOS.write(grouped, in: root.view, terms: groupedTerms, rows: groupedRows))
        groupedNode.scrollsToTop()
        grouped.bounds.origin = CGPoint(x: 40, y: -120)
        XCTAssertTrue(ScrollInsetsIOS.write(grouped, in: root.view, terms: groupedTerms, rows: groupedRows))
        XCTAssertEqual(grouped.contentOffset.x, 0, accuracy: 0.5, "stray X is clamped on GroupedCollectionView")
        XCTAssertEqual(grouped.contentOffset.y, -120, accuracy: 0.5, "GroupedCollectionView scrollsToTop Y hold is preserved even while X clamps")
        groupedNode.endScrollToTop()
        groupedNode.removeFromSuperview()

        // Active `UIRefreshControl` keeps its Y hold on `ScrollView` even while stray X clamps.
        let refreshScroll = ScrollView(frame: CGRect(x: 0, y: 0, width: 320, height: 500))
        refreshScroll.contentSize = CGSize(width: 320, height: 2000)
        root.view.addSubview(refreshScroll)
        let control = UIRefreshControl()
        refreshScroll.refreshControl = control
        root.view.layoutIfNeeded()
        XCTAssertTrue(ScrollInsetsIOS.write(refreshScroll, in: root.view, terms: groupedTerms, rows: groupedRows))
        control.beginRefreshing()
        refreshScroll.bounds.origin = CGPoint(x: 40, y: -160)
        XCTAssertTrue(ScrollInsetsIOS.write(refreshScroll, in: root.view, terms: groupedTerms, rows: groupedRows))
        XCTAssertEqual(refreshScroll.contentOffset.x, 0, accuracy: 0.5, "stray X is clamped on refreshing ScrollView")
        XCTAssertEqual(refreshScroll.contentOffset.y, -160, accuracy: 0.5, "refreshing Y hold is preserved even while X clamps")
        control.endRefreshing()
        refreshScroll.removeFromSuperview()
    }

    /// A scroller off a window, scrolled near its end, keeps its `scrollTop` as its reach grows into a band that
    /// appeared meanwhile (a fold or a turn under a pushed route): back in a window, a card near the end is where it was.
    func testAScrollerOffAWindowKeepsItsScrollTopAsItsReachGrows() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the writer writes in a window") }
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        root.view.layoutIfNeeded()
        let base = root.view.safeAreaInsets
        func terms(_ bottom: CGFloat) -> [String: Any] {
            ["reach": [0, 0, Double(bottom), 0], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
             "keyboard": [0, 0, 0, 0], "bandReaches": [true, true, true, true], "container": [true, true, true, true]]
        }
        let p = Presenter()
        presenter = p
        p.viewport.frame = root.view.bounds
        root.view.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll", "overflow_x": "hidden"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "card"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 2700.0, "w": 400.0, "h": 100.0],
            ["op": "content", "id": 1, "w": 400.0, "h": 3000.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": terms(0)],
        ]))
        root.view.layoutIfNeeded()
        let sv = try XCTUnwrap(p.views[1]?.scroll)
        let card = try XCTUnwrap(p.views[2])
        func winY(_ v: UIView) -> CGFloat { v.convert(v.bounds, to: window).minY }
        sv.contentOffset.y = 2350 - sv.adjustedContentInset.top
        let before = winY(card)

        // Off the window a 100-point band appears below the box, and the kernel reaches the scroller into it
        p.viewport.removeFromSuperview()
        root.additionalSafeAreaInsets.bottom = max(0, 200 - base.bottom)
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": terms(100)]]))
        XCTAssertEqual(sv.bounds.height, 700, accuracy: 0.5, "the scroller reaches into the band")
        root.view.addSubview(p.viewport)
        root.view.layoutIfNeeded()
        XCTAssertEqual(sv.adjustedContentInset.bottom, 100, accuracy: 0.5, "back in the window the band is its inset")
        XCTAssertEqual(winY(card), before, accuracy: 0.5, "the card near the end is where it was")
    }

    /// An Exact list following its end, filling the root view of a window of `scene`, 3000 tall,
    /// and the root view, the owner's view here.
    private func follower(in scene: UIWindowScene) throws -> (ScrollView, UIView) {
        let p = Presenter()
        presenter = p
        let (_, owner) = try scrollView(in: scene)
        p.viewport.frame = owner.bounds
        owner.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["scrollFollowEnd": "true"], "style": ["overflow_y": "scroll"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": owner.bounds.width, "h": owner.bounds.height],
            ["op": "content", "id": 1, "w": owner.bounds.width, "h": 3000],
        ]))
        owner.layoutIfNeeded()
        let scroll = try XCTUnwrap(p.views[1]?.scroll as? ScrollView)
        XCTAssertEqual(scroll.contentSize.height, 3000, accuracy: 1)
        return (scroll, owner)
    }

    /// `scroll` filling a window of the test host's `scene`, the scene's size, under the window's
    /// safe area, with content `content` tall, and the root view, the owner's view here.
    private func scrollView(in scene: UIWindowScene, content: CGFloat = 5000, _ scroll: UIScrollView = UIScrollView()) throws -> (UIScrollView, UIView) {
        let window = UIWindow(windowScene: scene)
        window.frame = scene.coordinateSpace.bounds
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        scroll.frame = root.view.bounds
        scroll.contentSize = CGSize(width: root.view.bounds.width, height: content)
        root.view.addSubview(scroll)
        root.view.layoutIfNeeded()
        return (scroll, root.view)
    }
}

/// A scroll view that records the adjusted insets its reactions see, held as Exact's are.
private final class Reacting: UIScrollView {
    var seen: [UIEdgeInsets] = []
    override func adjustedContentInsetDidChange() {
        super.adjustedContentInsetDidChange()
        SafeAreaSteps.react(self) { [unowned self] in seen.append(adjustedContentInset) }
    }
}

/// A scroll view the reader is dragging.
private final class Dragged: UIScrollView {
    override var isTracking: Bool { true }
    override var isDragging: Bool { true }
}

/// A decelerating scroll view that counts direct `contentOffset` writes.
private final class RecordingDeceleratingScroll: ScrollView {
    var offsetWrites = 0
    override var isDecelerating: Bool { true }
    override var contentOffset: CGPoint {
        get { super.contentOffset }
        set { offsetWrites += 1; super.contentOffset = newValue }
    }
}

/// A scroll view that models UIKit's async `UIRefreshControl` collapse animation, where
/// `adjustedContentInset.top` still holds residual spinner room after `isRefreshing` becomes `false`.
private final class CollapsingRefreshScroll: ScrollView {
    var residualRefreshTop: CGFloat = 0
    override var adjustedContentInset: UIEdgeInsets {
        var inset = super.adjustedContentInset
        inset.top += residualRefreshTop
        return inset
    }
}
#endif
