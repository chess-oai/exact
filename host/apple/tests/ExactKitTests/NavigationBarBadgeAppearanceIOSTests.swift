#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

extension NavigationBarBadgeIOSTests {
    /// #3417: a painted badge resolves tint fills and foregrounds identically to UIKit's
    /// platform badge when the navigation bar dims and restores: on iOS 26+, an authored
    /// `accent-color` stays undimmed, an inherited bar tint dims once (not twice), and
    /// partial-tint fills stay unchanged; on pre-26 (`usesNativeBadge: false`), full `@tint`
    /// stays undimmed matching `composite(onto:)` and preserves root/bar tint colours.
    func testDimmedTintBadgeMatchesPlatformBadgeColor() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("Liquid Glass bar items are iOS 26+") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "rendering a navigation bar requires a window scene") }

        struct Sample {
            let normal: (UInt8, UInt8, UInt8, UInt8)
            let dimmed: (UInt8, UInt8, UInt8, UInt8)
            let restored: (UInt8, UInt8, UInt8, UInt8)
            let paintedNormal: (UInt8, UInt8, UInt8, UInt8)?
            let paintedDimmed: (UInt8, UInt8, UInt8, UInt8)?
            let paintedRestored: (UInt8, UInt8, UInt8, UInt8)?
            let barDimmedTint: (UInt8, UInt8, UInt8, UInt8)
        }

        func probe(accentHex: [Double]?, barTint: UIColor?, bg: Any, fg: Any? = nil,
                   text: String? = nil, authored: Bool) throws -> Sample {
            let p = Presenter()
            defer { p.reset() }
            var style: [String: Any] = ["background_color": bg]
            if authored {
                style["width"] = text == nil ? 6 : 24
                style["height"] = text == nil ? 6 : 24
                style["border_radius_top_left"] = 3
                style["border_radius_top_right"] = 3
                style["border_radius_bottom_right"] = 3
                style["border_radius_bottom_left"] = 3
            }
            var itemBadge: [String: Any] = ["text": text ?? NSNull(), "background": bg, "style": style]
            if let fg { itemBadge["foreground"] = fg }
            let face = try makeBarFace(symbol: "line.3.horizontal.decrease.circle", itemBadge: itemBadge)
            p.buttonFace = { _ in face }
            var btnStyle: [String: Any] = [:]
            if let accentHex {
                btnStyle["accent_color"] = accentHex
                btnStyle["written"] = ["accent_color"]
            }
            p.apply(wireBatch([
                ["op": "create", "id": 100, "kind": "view", "props": ["semanticTag": "header"]],
                ["op": "create", "id": 1, "kind": "control", "handlers": ["press"],
                 "props": ["type": "button", "accessibilityLabel": "Filters"],
                 "style": btnStyle],
                ["op": "children", "id": 100, "ids": [1]],
                ["op": "roots", "ids": [100]],
            ]))
            let route = RouteController(try XCTUnwrap(p.views[100]))
            let nav = UINavigationController(navigationBarClass: RouteNavigationBar.self, toolbarClass: nil)
            nav.setViewControllers([route], animated: false)
            if let barTint { nav.navigationBar.tintColor = barTint }
            let win = UIWindow(windowScene: scene)
            win.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
            win.traitOverrides.userInterfaceStyle = .light
            win.rootViewController = nav
            win.makeKeyAndVisible()
            defer { win.isHidden = true }
            let item = p.navigationHost.barItem(HeaderShape.Item(try XCTUnwrap(p.views[1])), route)
            route.navigationItem.rightBarButtonItems = [item]
            win.updateTraitsIfNeeded()
            nav.view.layoutIfNeeded()
            waitFor("bar item laid out") { item.frame(in: nav.navigationBar) != nil }
            if authored {
                waitFor("authored badge painted") { (item as? BadgeBarItem)?.badgeView.superview != nil }
            }

            func sample(mode: UIView.TintAdjustmentMode) throws -> ((UInt8, UInt8, UInt8, UInt8), (UInt8, UInt8, UInt8, UInt8)?) {
                nav.navigationBar.tintAdjustmentMode = mode
                nav.view.layoutIfNeeded()
                waitForMainQueue()
                let f = try XCTUnwrap(item.frame(in: nav.navigationBar))
                let (shot, origin) = renderBar(nav.navigationBar, around: f)
                let center = CGPoint(x: f.maxX - 2.5 - origin.x, y: f.minY + 2.5 - origin.y)
                let cg = try XCTUnwrap(shot.cgImage)
                let rendered = try XCTUnwrap(SharePictureCase.rgba(
                    cg, x: Int((center.x * shot.scale).rounded()), y: Int((center.y * shot.scale).rounded())
                ))
                let painted: (UInt8, UInt8, UInt8, UInt8)? = (item as? BadgeBarItem)?.badgeView.image?.cgImage.flatMap {
                    SharePictureCase.rgba($0, x: $0.width / 2, y: $0.height / 2)
                }
                return (rendered, painted)
            }

            let (n, pn) = try sample(mode: .normal)
            let (d, pd) = try sample(mode: .dimmed)
            let barTintImg = UIGraphicsImageRenderer(size: CGSize(width: 2, height: 2)).image { ctx in
                ctx.cgContext.setFillColor(nav.navigationBar.tintColor.resolvedColor(with: nav.navigationBar.traitCollection).cgColor)
                ctx.cgContext.fill(CGRect(x: 0, y: 0, width: 2, height: 2))
            }
            let barDimmedTint = try XCTUnwrap(SharePictureCase.rgba(try XCTUnwrap(barTintImg.cgImage), x: 1, y: 1))
            let (r, pr) = try sample(mode: .normal)
            return Sample(normal: n, dimmed: d, restored: r, paintedNormal: pn, paintedDimmed: pd, paintedRestored: pr, barDimmedTint: barDimmedTint)
        }

        func assertRGB(_ actual: (UInt8, UInt8, UInt8, UInt8), matches expected: (UInt8, UInt8, UInt8, UInt8),
                       accuracy: Int = 4, _ message: String) {
            XCTAssertEqual(Int(actual.0), Int(expected.0), accuracy: accuracy, "\(message) R: \(actual) vs \(expected)")
            XCTAssertEqual(Int(actual.1), Int(expected.1), accuracy: accuracy, "\(message) G: \(actual) vs \(expected)")
            XCTAssertEqual(Int(actual.2), Int(expected.2), accuracy: accuracy, "\(message) B: \(actual) vs \(expected)")
            XCTAssertEqual(Int(actual.3), Int(expected.3), accuracy: accuracy, "\(message) A: \(actual) vs \(expected)")
        }

        let tintBg: [String: Any] = ["sys": "@tint", "c": [0, 122, 255, 255]]
        let shareBg: [String: Any] = ["sys": "@tint/0.2", "c": [0, 122, 255, 51]]
        let blue: [Double] = [0, 122, 255, 255]
        let customBarTint = UIColor(red: 1, green: 0, blue: 128.0 / 255.0, alpha: 1)

        // 1. Authored accent-color="#007aff" + AccentColor dot: stays full blue [0, 122, 255, 255] when dimmed.
        let sysAcc = try probe(accentHex: blue, barTint: nil, bg: tintBg, authored: false)
        let ownAcc = try probe(accentHex: blue, barTint: nil, bg: tintBg, authored: true)
        assertRGB(ownAcc.normal, matches: sysAcc.normal, "accent+tint normal")
        assertRGB(ownAcc.dimmed, matches: sysAcc.dimmed, "accent+tint dimmed stays blue like UIKit")
        assertRGB(ownAcc.restored, matches: sysAcc.restored, "accent+tint restored")
        assertRGB(try XCTUnwrap(ownAcc.paintedDimmed), matches: (0, 122, 255, 255), accuracy: 1,
                  "painted dimmed accent dot stays [0, 122, 255, 255]")

        // 2. Inherited bar tint (default & custom) + AccentColor dot: dims once to UIKit's `bar.tintColor`
        // (alpha ~204, never double-dimmed ~163) and restores on normal.
        for (label, barTint) in [("defaultBar", nil as UIColor?), ("customBar", customBarTint)] {
            let sys = try probe(accentHex: nil, barTint: barTint, bg: tintBg, authored: false)
            let own = try probe(accentHex: nil, barTint: barTint, bg: tintBg, authored: true)
            assertRGB(own.normal, matches: sys.normal, "\(label)+tint normal")
            assertRGB(own.restored, matches: sys.restored, "\(label)+tint restored")
            XCTAssertEqual(Int(sys.dimmed.0), Int(sys.dimmed.2), accuracy: 2, "\(label) UIKit dimmed indicator is neutral gray")
            XCTAssertEqual(Int(own.dimmed.0), Int(own.dimmed.2), accuracy: 2, "\(label) painted dimmed dot is neutral gray")
            assertRGB(try XCTUnwrap(own.paintedDimmed), matches: own.barDimmedTint, accuracy: 2,
                      "\(label)+tint dimmed matches bar.tintColor once (not double-dimmed)")
            XCTAssertEqual(Int(try XCTUnwrap(own.paintedDimmed).3), 204, accuracy: 2,
                           "\(label) inherited dimmed bar tint must dim once (alpha ~204), not twice (~163)")
        }

        // 3. Partial tint share (@tint/0.2) on iOS 26+: stays unchanged when dimmed like nativeBadge.
        let sysShare = try probe(accentHex: nil, barTint: nil, bg: shareBg, authored: false)
        let ownShare = try probe(accentHex: nil, barTint: nil, bg: shareBg, authored: true)
        XCTAssertGreaterThan(Int(sysShare.dimmed.2) - Int(sysShare.dimmed.0), 40,
                             "UIKit share0.2 stays tinted when dimmed: \(sysShare.dimmed)")
        XCTAssertGreaterThan(Int(ownShare.dimmed.2) - Int(ownShare.dimmed.0), 40,
                             "painted share0.2 stays tinted when dimmed: \(ownShare.dimmed)")
        let sharePaintedDim = try XCTUnwrap(ownShare.paintedDimmed)
        assertRGB(sharePaintedDim, matches: try XCTUnwrap(ownShare.paintedNormal), accuracy: 1,
                  "painted share0.2 stays unchanged when dimmed on iOS 26+")
        XCTAssertGreaterThan(Int(sharePaintedDim.2) - Int(sharePaintedDim.0), 30,
                             "painted share0.2 stays blue rather than dimmed gray: \(sharePaintedDim)")

        // 4. Foreground AccentColor text: accent stays blue when dimmed; inherited bar tint dims once and restores.
        let ownFgAcc = try probe(accentHex: blue, barTint: nil, bg: [0, 0, 0, 255], fg: tintBg, text: "8", authored: true)
        assertRGB(try XCTUnwrap(ownFgAcc.paintedDimmed), matches: try XCTUnwrap(ownFgAcc.paintedNormal), accuracy: 1,
                  "foreground AccentColor with button accent stays blue when dimmed")
        let ownFgDef = try probe(accentHex: nil, barTint: nil, bg: [0, 0, 0, 255], fg: tintBg, text: "8", authored: true)
        let fgDefDim = try XCTUnwrap(ownFgDef.paintedDimmed)
        XCTAssertEqual(Int(fgDefDim.0), Int(fgDefDim.2), accuracy: 4, "inherited foreground AccentColor dims to gray")
        XCTAssertGreaterThan(Int(fgDefDim.0), 92, "inherited foreground dims once (~99 over black), not twice (~86): \(fgDefDim)")
        assertRGB(try XCTUnwrap(ownFgDef.paintedRestored), matches: try XCTUnwrap(ownFgDef.paintedNormal), accuracy: 1,
                  "inherited foreground AccentColor restores when bar returns to normal")

        // 5. Pre-26 (`usesNativeBadge: false`) on a real dimmed navigation bar with real bar traits:
        // default tint matches the legacy composite (stays undimmed blue, not dimmed gray), and
        // non-blue root `accent-color` or custom `navigationBar.tintColor` stays undimmed pink.
        func probePre26Dimmed(rootAccent: [Double]?, barTint: UIColor?, startDimmed: Bool = false) throws -> (comp: (UInt8, UInt8, UInt8, UInt8), painted: (UInt8, UInt8, UInt8, UInt8)) {
            let p = Presenter()
            defer { p.reset() }
            var faces: [UInt32: ButtonFace] = [:]
            faces[1] = try makeBarFace(symbol: "bell", itemBadge: [
                "text": NSNull(), "background": tintBg, "style": ["background_color": tintBg],
            ])
            faces[2] = try makeBarFace(symbol: "bell", itemBadge: [
                "text": NSNull(), "background": tintBg,
                "style": ["width": 6, "height": 6, "background_color": tintBg],
            ])
            p.buttonFace = { faces[$0] ?? ButtonFace() }
            let headerStyle: [String: Any] = rootAccent.map { ["accent_color": $0] } ?? [:]
            p.apply(wireBatch([
                ["op": "create", "id": 100, "kind": "view", "props": ["semanticTag": "header"], "style": headerStyle],
                ["op": "create", "id": 1, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "Legacy"]],
                ["op": "create", "id": 2, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "Sized"]],
                ["op": "children", "id": 100, "ids": [1, 2]],
                ["op": "roots", "ids": [100]],
            ]))
            let route = RouteController(try XCTUnwrap(p.views[100]))
            let nav = UINavigationController(navigationBarClass: RouteNavigationBar.self, toolbarClass: nil)
            nav.setViewControllers([route], animated: false)
            if let barTint { nav.navigationBar.tintColor = barTint }
            let win = UIWindow(windowScene: scene)
            win.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
            win.traitOverrides.userInterfaceStyle = .light
            if rootAccent != nil, let appTint = p.accent.tint { win.tintColor = appTint }
            win.rootViewController = nav
            win.makeKeyAndVisible()
            defer { win.isHidden = true }
            if startDimmed {
                win.updateTraitsIfNeeded()
                nav.view.layoutIfNeeded()
                nav.view.tintAdjustmentMode = .dimmed
            }
            let compItem = p.navigationHost.barItem(HeaderShape.Item(try XCTUnwrap(p.views[1]), usesNativeBadge: false), route)
            let sizedItem = try XCTUnwrap(p.navigationHost.barItem(HeaderShape.Item(try XCTUnwrap(p.views[2]), usesNativeBadge: false), route) as? BadgeBarItem)
            route.navigationItem.rightBarButtonItems = [compItem, sizedItem]
            win.updateTraitsIfNeeded()
            nav.view.layoutIfNeeded()
            waitFor("pre-26 sized badge painted") { sizedItem.badgeView.superview != nil }
            if !startDimmed {
                nav.navigationBar.tintAdjustmentMode = .dimmed
                p.navigationHost.retintBarFaces(in: nav)
            }
            win.updateTraitsIfNeeded()
            nav.view.layoutIfNeeded()
            waitForMainQueue()
            XCTAssertEqual(nav.navigationBar.tintAdjustmentMode, .dimmed)
            if startDimmed {
                let overlay = try XCTUnwrap(nav.navigationBar.subviews.first { $0 is BarBadgeOverlay } as? BarBadgeOverlay)
                XCTAssertNil(overlay.restingTint, "bar dimmed before overlay mounted has no restingTint and uses carriedTint fallback")
            }
            let compCG = try XCTUnwrap(compItem.image?.cgImage)
            let compPx = try XCTUnwrap(SharePictureCase.rgba(compCG, x: compCG.width - Int(4 * (compItem.image?.scale ?? 1)), y: Int(4 * (compItem.image?.scale ?? 1))))
            let sizedCG = try XCTUnwrap(sizedItem.badgeView.image?.cgImage)
            let sizedPx = try XCTUnwrap(SharePictureCase.rgba(sizedCG, x: sizedCG.width / 2, y: sizedCG.height / 2))
            return (compPx, sizedPx)
        }
        let pre26Default = try probePre26Dimmed(rootAccent: nil, barTint: nil)
        assertRGB(pre26Default.painted, matches: pre26Default.comp, accuracy: 2,
                  "pre-26 dimmed @tint dot matches legacy composite undimmed blue under real bar traits")
        let pre26RootPink = try probePre26Dimmed(rootAccent: [255, 0, 128, 255], barTint: nil)
        assertRGB(pre26RootPink.painted, matches: (255, 0, 128, 255), accuracy: 2,
                  "pre-26 dimmed @tint dot keeps root accent-color pink under real bar traits")
        let pre26StartDimmedPink = try probePre26Dimmed(rootAccent: [255, 0, 128, 255], barTint: nil, startDimmed: true)
        assertRGB(pre26StartDimmedPink.painted, matches: (255, 0, 128, 255), accuracy: 2,
                  "pre-26 @tint dot created while already dimmed keeps root accent-color pink")
        let pre26CustomBar = try probePre26Dimmed(rootAccent: nil, barTint: customBarTint)
        assertRGB(pre26CustomBar.painted, matches: (255, 0, 128, 255), accuracy: 2,
                  "pre-26 dimmed @tint dot keeps custom navigationBar.tintColor pink under real bar traits")
    }

    /// #3417: popping back to a route whose sized badge was cached before an appearance or
    /// bar-tint change while another route was on top must repaint both nav-bar and toolbar badges.
    func testSizedBadgeRepaintsOnPopAfterAppearanceAndTintChangeWhileCovered() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("Liquid Glass bar items are iOS 26+") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "rendering a navigation bar requires a window scene") }

        let p = Presenter()
        defer { p.reset() }
        let lightDarkBg: [[Double]] = [[255, 0, 0, 255], [0, 255, 0, 255]]
        let tintBg: [String: Any] = ["sys": "@tint", "c": [0, 122, 255, 255]]
        var faces: [UInt32: ButtonFace] = [:]
        faces[1] = try makeBarFace(symbol: "bell", itemBadge: [
            "text": NSNull(), "background": lightDarkBg,
            "style": ["width": 6, "height": 6, "background_color": lightDarkBg],
        ])
        faces[2] = try makeBarFace(symbol: "star", itemBadge: [
            "text": NSNull(), "background": tintBg,
            "style": ["width": 6, "height": 6, "background_color": tintBg],
        ])
        faces[3] = try makeBarFace(symbol: "tray", itemBadge: [
            "text": NSNull(), "background": lightDarkBg,
            "style": ["width": 6, "height": 6, "background_color": lightDarkBg],
        ])
        faces[4] = try makeBarFace(symbol: "tray", itemBadge: [
            "text": NSNull(), "background": lightDarkBg,
            "style": ["width": 6, "height": 6, "background_color": lightDarkBg],
        ])
        p.buttonFace = { faces[$0] ?? ButtonFace() }
        p.apply(wireBatch([
            ["op": "create", "id": 1000, "kind": "view", "props": [:]],
            ["op": "create", "id": 100, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 101, "kind": "text", "props": ["text": "Route A", "accessibilityRole": "heading"]],
            ["op": "create", "id": 1, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "Scheme"]],
            ["op": "create", "id": 2, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "Tint"]],
            ["op": "create", "id": 3, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "ToolA"]],
            ["op": "create", "id": 2000, "kind": "view", "props": [:]],
            ["op": "create", "id": 200, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 201, "kind": "text", "props": ["text": "Route B", "accessibilityRole": "heading"]],
            ["op": "create", "id": 4, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "ToolB"]],
            ["op": "children", "id": 100, "ids": [101, 1, 2, 3]],
            ["op": "children", "id": 1000, "ids": [100]],
            ["op": "children", "id": 200, "ids": [201, 4]],
            ["op": "children", "id": 2000, "ids": [200]],
            ["op": "roots", "ids": [1000, 2000]],
        ]))
        let routeA = RouteController(try XCTUnwrap(p.views[1000]))
        let routeB = RouteController(try XCTUnwrap(p.views[2000]))
        let toolStoreA = BottomToolbarItems(routeA), toolStoreB = BottomToolbarItems(routeB)
        routeA.bottomToolbar = toolStoreA
        routeB.bottomToolbar = toolStoreB
        let nav = UINavigationController(navigationBarClass: RouteNavigationBar.self, toolbarClass: nil)
        let stack = p.navigationHost.registerStack(nav)
        stack.hatchTintsBar = true
        nav.setViewControllers([routeA], animated: false)
        nav.setToolbarHidden(false, animated: false)
        nav.navigationBar.tintColor = UIColor(red: 1, green: 0, blue: 0.5, alpha: 1)
        let win = UIWindow(windowScene: scene)
        win.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        win.traitOverrides.userInterfaceStyle = .light
        win.rootViewController = nav
        win.makeKeyAndVisible()
        defer { win.isHidden = true }

        let schemeItem = try XCTUnwrap(p.navigationHost.barItem(HeaderShape.Item(try XCTUnwrap(p.views[1])), routeA) as? BadgeBarItem)
        let tintItem = try XCTUnwrap(p.navigationHost.barItem(HeaderShape.Item(try XCTUnwrap(p.views[2])), routeA) as? BadgeBarItem)
        routeA.navigationItem.rightBarButtonItems = [schemeItem, tintItem]
        let toolA = try XCTUnwrap(p.navigationHost.barItem(HeaderShape.Item(try XCTUnwrap(p.views[3])), toolStoreA) as? BadgeBarItem)
        let toolB = try XCTUnwrap(p.navigationHost.barItem(HeaderShape.Item(try XCTUnwrap(p.views[4])), toolStoreB) as? BadgeBarItem)
        routeA.setToolbarItems([toolA], animated: false)
        routeB.setToolbarItems([toolB], animated: false)
        p.navigationHost.layoutToolbarBadges(in: nav)
        win.updateTraitsIfNeeded(); nav.view.layoutIfNeeded()
        waitFor("route A badges painted") {
            schemeItem.badgeView.superview != nil && tintItem.badgeView.superview != nil && toolA.badgeView.superview != nil
        }

        func centerPx(_ item: BadgeBarItem) throws -> (UInt8, UInt8, UInt8, UInt8) {
            let cg = try XCTUnwrap(item.badgeView.image?.cgImage)
            return try XCTUnwrap(SharePictureCase.rgba(cg, x: cg.width / 2, y: cg.height / 2))
        }
        let lightScheme = try centerPx(schemeItem)
        XCTAssertGreaterThan(lightScheme.0, 200); XCTAssertLessThan(lightScheme.1, 40)
        let initialTint = try centerPx(tintItem)
        XCTAssertGreaterThan(initialTint.0, 200); XCTAssertLessThan(initialTint.1, 40)
        let lightTool = try centerPx(toolA)
        XCTAssertGreaterThan(lightTool.0, 200); XCTAssertLessThan(lightTool.1, 40)

        let navOverlay = try XCTUnwrap(nav.navigationBar.subviews.first { $0 is BarBadgeOverlay } as? BarBadgeOverlay)
        let toolOverlay = try XCTUnwrap(nav.view.subviews.first { $0 is BarBadgeOverlay } as? BarBadgeOverlay)
        let navGenBefore = navOverlay.repaintGeneration
        let toolGenBefore = toolOverlay.repaintGeneration
        let sameNavFrame = try XCTUnwrap(schemeItem.frame(in: navOverlay))
        let sameToolFrame = try XCTUnwrap(toolA.frame(in: toolOverlay))
        let fixedClip = CGRect(x: 0, y: 0, width: 402, height: 874)
        // Pin an exact `(frame, clip)` cache entry on each item before pushing Route B so
        // cache invalidation is verified directly even if UIKit adjusts frames during pop.
        schemeItem.placeBadge(in: navOverlay, frame: sameNavFrame, clip: fixedClip, traitsFrom: navOverlay)
        tintItem.placeBadge(in: navOverlay, frame: sameNavFrame, clip: fixedClip, traitsFrom: navOverlay)
        toolA.placeBadge(in: toolOverlay, frame: sameToolFrame, clip: fixedClip, traitsFrom: toolOverlay)

        // Push Route B, switch dark mode + bar tint while Route A is covered, then pop back.
        nav.pushViewController(routeB, animated: false)
        p.navigationHost.layoutToolbarBadges(in: nav)
        nav.view.layoutIfNeeded()
        waitFor("route B toolbar badge painted") { toolB.badgeView.superview != nil }
        win.traitOverrides.userInterfaceStyle = .dark
        nav.navigationBar.tintColor = UIColor(red: 0, green: 1, blue: 0, alpha: 1)
        win.updateTraitsIfNeeded(); nav.view.layoutIfNeeded(); waitForMainQueue()
        XCTAssertGreaterThan(navOverlay.repaintGeneration, navGenBefore, "appearance/tint change increments nav overlay generation")
        XCTAssertGreaterThan(toolOverlay.repaintGeneration, toolGenBefore, "appearance change increments toolbar overlay generation")

        // Direct exact-same-(frame, clip) cache check while Route A's items were covered.
        schemeItem.placeBadge(in: navOverlay, frame: sameNavFrame, clip: fixedClip, traitsFrom: navOverlay)
        tintItem.placeBadge(in: navOverlay, frame: sameNavFrame, clip: fixedClip, traitsFrom: navOverlay)
        toolA.placeBadge(in: toolOverlay, frame: sameToolFrame, clip: fixedClip, traitsFrom: toolOverlay)
        let directScheme = try centerPx(schemeItem)
        XCTAssertGreaterThan(directScheme.1, 200, "exact-same-frame nav light-dark badge must repaint on generation bump, got \(directScheme)")
        XCTAssertLessThan(directScheme.0, 40)
        let directTint = try centerPx(tintItem)
        XCTAssertGreaterThan(directTint.1, 200, "exact-same-frame nav AccentColor badge must repaint on generation bump, got \(directTint)")
        XCTAssertLessThan(directTint.0, 40)
        let directTool = try centerPx(toolA)
        XCTAssertGreaterThan(directTool.1, 200, "exact-same-frame toolbar badge must repaint on generation bump, got \(directTool)")
        XCTAssertLessThan(directTool.0, 40)

        // End-to-end pop back to Route A and also verify overlay replacement (new overlayID) repaints.
        nav.popViewController(animated: false)
        p.navigationHost.layoutToolbarBadges(in: nav)
        nav.view.layoutIfNeeded(); waitForMainQueue()
        waitFor("route A badges restored") {
            schemeItem.badgeView.superview != nil && tintItem.badgeView.superview != nil && toolA.badgeView.superview != nil
        }

        let darkScheme = try centerPx(schemeItem)
        XCTAssertGreaterThan(darkScheme.1, 200, "popped light-dark badge must repaint dark green, got \(darkScheme)")
        XCTAssertLessThan(darkScheme.0, 40, "popped light-dark badge must not keep stale light red, got \(darkScheme)")
        let updatedTint = try centerPx(tintItem)
        XCTAssertGreaterThan(updatedTint.1, 200, "popped AccentColor badge must repaint new green bar tint, got \(updatedTint)")
        XCTAssertLessThan(updatedTint.0, 40, "popped AccentColor badge must not keep stale pink tint, got \(updatedTint)")
        let darkTool = try centerPx(toolA)
        XCTAssertGreaterThan(darkTool.1, 200, "popped bottom-toolbar light-dark badge must repaint dark green, got \(darkTool)")
        XCTAssertLessThan(darkTool.0, 40, "popped bottom-toolbar badge must not keep stale light red, got \(darkTool)")

        // Push Route B without a bottom toolbar (destroying the toolbar overlay), switch back to light mode,
        // then pop back to Route A so a fresh BarBadgeOverlay (new overlayID) repaints toolA red.
        routeB.setToolbarItems(nil, animated: false)
        routeB.bottomToolbar = nil
        nav.pushViewController(routeB, animated: false)
        p.navigationHost.layoutToolbarBadges(in: nav)
        XCTAssertNil(stack.toolbarBadges, "toolbarless route removes toolbar overlay")
        win.traitOverrides.userInterfaceStyle = .light
        win.updateTraitsIfNeeded(); nav.view.layoutIfNeeded(); waitForMainQueue()
        nav.popViewController(animated: false)
        p.navigationHost.layoutToolbarBadges(in: nav)
        nav.view.layoutIfNeeded(); waitForMainQueue()
        waitFor("route A toolbar badge painted on fresh overlay") { toolA.badgeView.superview != nil }
        let restoredLightTool = try centerPx(toolA)
        XCTAssertGreaterThan(restoredLightTool.0, 200, "fresh toolbar overlay must repaint light red, got \(restoredLightTool)")
        XCTAssertLessThan(restoredLightTool.1, 40)
    }

    /// #3417 review: bottom-toolbar painted badges repaint when `nav.toolbar.tintColor` changes,
    /// ignore a tinted `UITabBar` when displayed beside it (using the tab bar only for clipping),
    /// and apply the 4 pt inward horizontal anchor on shared-background items.
    func testBottomToolbarBadgeRepaintsOnToolbarTintIgnoresTabBarTintAndInsetsSharedBackground() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("Liquid Glass bar items are iOS 26+") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "rendering toolbars requires a window scene") }

        let tintBg: [String: Any] = ["sys": "@tint", "c": [0, 122, 255, 255]]
        func centerPx(_ item: BadgeBarItem) throws -> (UInt8, UInt8, UInt8, UInt8) {
            let cg = try XCTUnwrap(item.badgeView.image?.cgImage)
            return try XCTUnwrap(SharePictureCase.rgba(cg, x: cg.width / 2, y: cg.height / 2))
        }

        // (a) Changing displayed toolbar tint repaints sibling bottom-toolbar overlay without a layout batch.
        do {
            let p = Presenter()
            defer { p.reset() }
            let face = try makeBarFace(symbol: "tray", style: nil, itemBadge: [
                "text": NSNull(), "background": tintBg,
                "style": ["width": 6, "height": 6, "background_color": tintBg],
            ])
            p.buttonFace = { _ in face }
            p.apply(wireBatch([
                ["op": "create", "id": 100, "kind": "view", "props": [:]],
                ["op": "create", "id": 1, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "Inbox"]],
                ["op": "children", "id": 100, "ids": [1]],
                ["op": "roots", "ids": [100]],
            ]))
            let route = RouteController(try XCTUnwrap(p.views[100]))
            let store = BottomToolbarItems(route)
            route.bottomToolbar = store
            let nav = UINavigationController(navigationBarClass: RouteNavigationBar.self, toolbarClass: nil)
            _ = p.navigationHost.registerStack(nav)
            nav.setViewControllers([route], animated: false)
            nav.setToolbarHidden(false, animated: false)
            nav.toolbar.tintColor = UIColor(red: 1, green: 0, blue: 0, alpha: 1)
            let win = UIWindow(windowScene: scene)
            win.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
            win.traitOverrides.userInterfaceStyle = .light
            win.rootViewController = nav
            win.makeKeyAndVisible()
            defer { win.isHidden = true }

            let item = try XCTUnwrap(p.navigationHost.barItem(HeaderShape.Item(try XCTUnwrap(p.views[1])), store) as? BadgeBarItem)
            route.setToolbarItems([item], animated: false)
            p.navigationHost.layoutToolbarBadges(in: nav)
            win.updateTraitsIfNeeded(); nav.view.layoutIfNeeded()
            waitFor("toolbar badge painted red") { item.badgeView.superview != nil }
            let red = try centerPx(item)
            XCTAssertGreaterThan(red.0, 200, "initial toolbar badge takes red toolbar tint: \(red)")
            XCTAssertLessThan(red.1, 40)

            nav.toolbar.tintColor = UIColor(red: 0, green: 1, blue: 0, alpha: 1)
            nav.view.layoutIfNeeded(); waitForMainQueue()
            let green = try centerPx(item)
            XCTAssertGreaterThan(green.1, 200, "updated toolbar tint must repaint badge green: \(green)")
            XCTAssertLessThan(green.0, 40)

            // (c-toolbar) Shared-background toolbar item sits 4 pt further inward than one hiding shared background.
            let overlay = try XCTUnwrap(nav.view.subviews.first { $0 is BarBadgeOverlay } as? BarBadgeOverlay)
            let itemFrame = try XCTUnwrap(item.frame(in: overlay))
            let sharedMidX = item.badgeView.frame.midX
            XCTAssertEqual(itemFrame.maxX - sharedMidX, 6.5, accuracy: 0.6,
                           "shared-background toolbar item anchors 6.5 pt inward from trailing edge")
            item.hidesSharedBackground = true
            overlay.setNeedsLayout(); overlay.layoutIfNeeded(); waitForMainQueue()
            let unsharedFrame = try XCTUnwrap(item.frame(in: overlay))
            XCTAssertEqual(unsharedFrame.maxX - item.badgeView.frame.midX, 2.5, accuracy: 0.6,
                           "unshared toolbar item anchors 2.5 pt inward from trailing edge")
        }

        // (b) Toolbar items beside a tinted tab bar take the navigation/window tint, never `tabBar.tintColor`.
        do {
            let p = Presenter()
            defer { p.reset() }
            let face = try makeBarFace(symbol: "bell", itemBadge: [
                "text": NSNull(), "background": tintBg,
                "style": ["width": 6, "height": 6, "background_color": tintBg],
            ])
            p.buttonFace = { _ in face }
            p.apply(wireBatch([
                ["op": "create", "id": 100, "kind": "view", "props": [:]],
                ["op": "create", "id": 1, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "Alerts"]],
                ["op": "children", "id": 100, "ids": [1]],
                ["op": "roots", "ids": [100]],
            ]))
            let route = RouteController(try XCTUnwrap(p.views[100]))
            let store = BottomToolbarItems(route)
            route.bottomToolbar = store
            let nav = UINavigationController(navigationBarClass: RouteNavigationBar.self, toolbarClass: nil)
            _ = p.navigationHost.registerStack(nav)
            nav.setViewControllers([route], animated: false)
            nav.setToolbarHidden(false, animated: false)
            let tabs = UITabBarController()
            tabs.viewControllers = [nav]
            tabs.tabBar.tintColor = UIColor(red: 1, green: 0, blue: 0, alpha: 1) // red tab bar must NOT leak
            let win = UIWindow(windowScene: scene)
            win.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
            win.traitOverrides.userInterfaceStyle = .light
            win.tintColor = UIColor(red: 0, green: 0.85, blue: 0, alpha: 1) // green app/nav tint
            win.rootViewController = tabs
            win.makeKeyAndVisible()
            defer { win.isHidden = true }

            let item = try XCTUnwrap(p.navigationHost.barItem(HeaderShape.Item(try XCTUnwrap(p.views[1])), store) as? BadgeBarItem)
            route.setToolbarItems([item], animated: false)
            p.navigationHost.layoutToolbarBadges(in: nav)
            win.updateTraitsIfNeeded(); tabs.view.layoutIfNeeded()
            waitFor("tab-adjacent toolbar badge painted") { item.badgeView.superview != nil }
            let px = try centerPx(item)
            XCTAssertGreaterThan(px.1, 180, "toolbar badge beside tinted tab bar keeps green nav/window tint: \(px)")
            XCTAssertLessThan(px.0, 40, "tab bar's red tint must not leak into bottom-toolbar badge: \(px)")
        }

        // (c-shared-capsule) Multi-item shared-background capsule in a navigation bar matches UIKit's indicator x center.
        do {
            let magenta: [Double] = [255, 0, 255, 255]
            func measureSharedNav(radius: Double?) throws -> (item: CGRect, badge: CGRect) {
                let p = Presenter()
                defer { p.reset() }
                var style: [String: Any] = ["background_color": magenta]
                if let radius {
                    for edge in ["top_left", "top_right", "bottom_right", "bottom_left"] {
                        style["border_radius_" + edge] = radius
                    }
                }
                let face = try makeBarFace(symbol: "bell", itemBadge: ["text": NSNull(), "background": magenta, "style": style])
                p.buttonFace = { _ in face }
                p.apply(wireBatch([
                    ["op": "create", "id": 100, "kind": "view", "props": ["semanticTag": "header"]],
                    ["op": "create", "id": 1, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "Inbox"]],
                    ["op": "children", "id": 100, "ids": [1]],
                    ["op": "roots", "ids": [100]],
                ]))
                let route = RouteController(try XCTUnwrap(p.views[100]))
                let nav = UINavigationController(navigationBarClass: RouteNavigationBar.self, toolbarClass: nil)
                nav.setViewControllers([route], animated: false)
                let win = UIWindow(windowScene: scene)
                win.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
                win.traitOverrides.userInterfaceStyle = .light
                win.rootViewController = nav
                win.makeKeyAndVisible()
                defer { win.isHidden = true }
                let item = p.navigationHost.barItem(HeaderShape.Item(try XCTUnwrap(p.views[1])), route)
                let peer = UIBarButtonItem(image: UIImage(systemName: "star"), style: .plain, target: nil, action: nil)
                route.navigationItem.rightBarButtonItems = [item, peer]
                win.updateTraitsIfNeeded(); nav.view.layoutIfNeeded()
                waitFor("shared nav item laid out") { item.frame(in: nav.navigationBar) != nil }
                waitForMainQueue()
                let fWin = nav.navigationBar.convert(try XCTUnwrap(item.frame(in: nav.navigationBar)), to: win)
                let (shot, origin) = renderBar(win, around: fWin)
                let bg = try XCTUnwrap(renderedColorBounds(in: shot) { r, g, b, _ in r > 200 && b > 200 && g < 80 }).offsetBy(dx: origin.x, dy: origin.y)
                return (fWin, bg)
            }
            let sys = try measureSharedNav(radius: nil)
            let own = try measureSharedNav(radius: 5)
            XCTAssertEqual(own.badge.midX - own.item.midX, sys.badge.midX - sys.item.midX, accuracy: 1.0,
                           "shared-background painted indicator must match UIKit's inward center, not sit 4 pt right")
        }
    }

    /// #3417 review: long count badges (`"999999"`) share UIKit's wrapped multi-line pill layout
    /// between `usesAuthoredGeometry` and `paint` (so `border-radius=10` is not dropped as full-round
    /// on a taller wrapped pill) and match UIKit's rendered dimensions differentially.
    func testLongCountBadgeSharesWrappedLayoutAndHonoursTenPointRadius() throws {
        let p = Presenter()
        defer { p.reset() }
        let magenta: [Double] = [255, 0, 255, 255]
        let green: [Double] = [0, 255, 0, 255]
        func makeBadge(radius: Double) throws -> BarItemBadge {
            var style: [String: Any] = ["background_color": magenta]
            for edge in ["top_left", "top_right", "bottom_right", "bottom_left"] {
                style["border_radius_" + edge] = radius
            }
            let face = try makeBarFace(symbol: "bell", itemBadge: [
                "text": "999999", "background": magenta, "foreground": green, "style": style,
            ])
            p.buttonFace = { _ in face }
            p.apply(wireBatch([
                ["op": "create", "id": 100, "kind": "view", "props": ["semanticTag": "header"]],
                ["op": "create", "id": 1, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "Inbox"]],
                ["op": "children", "id": 100, "ids": [1]],
                ["op": "roots", "ids": [100]],
            ]))
            return try XCTUnwrap(HeaderShape.Item(try XCTUnwrap(p.views[1])).itemBadge)
        }

        // Wrapped layout (iOS 27+): 6-digit count wraps to ~47 x 34.33 pt, so r=10 is NOT full-round.
        let r5 = try makeBadge(radius: 5)
        let r10 = try makeBadge(radius: 10)
        let r20 = try makeBadge(radius: 20)
        XCTAssertTrue(r5.usesAuthoredGeometry(usesSystemBadge: true, wrapsLongCount: true))
        XCTAssertTrue(r10.usesAuthoredGeometry(usesSystemBadge: true, wrapsLongCount: true),
                      "border-radius=10 must not be dropped as full-round on a taller wrapped pill")
        XCTAssertFalse(r20.usesAuthoredGeometry(usesSystemBadge: true, wrapsLongCount: true),
                       "border-radius>=half still stays on the full-round native pill")

        let painted = try XCTUnwrap(r10.paint(
            for: CGRect(x: 340, y: 20, width: 36, height: 36),
            visibleBounds: CGRect(x: 0, y: 0, width: 402, height: 874),
            tint: .systemBlue, dimmed: false, dark: false, rtl: false, scale: 3,
            usesSystemBadge: true, wrapsLongCount: true
        ))
        XCTAssertEqual(painted.frame.width, 47, accuracy: 1.5, "wrapped 6-digit pill width matches UIKit (~47 pt)")
        XCTAssertEqual(painted.frame.height, 34.33, accuracy: 1.0, "wrapped 6-digit pill height matches UIKit (~34.3 pt)")
        let glyphs = try XCTUnwrap(renderedColorBounds(in: painted.image) { r, g, b, _ in g > 160 && r < 120 && b < 120 })
        XCTAssertGreaterThan(glyphs.height, 18, "6-digit count renders wrapped onto two lines, got \(glyphs)")

        // Live differential check against UIKit's `UIBarButtonItem.Badge.string("999999")` on the host OS.
        if #available(iOS 26.0, *), let scene = hostedWindowScene() {
            func measureLive(radius: Double?) throws -> CGRect {
                let lp = Presenter()
                defer { lp.reset() }
                var style: [String: Any] = ["background_color": magenta]
                if let radius {
                    for edge in ["top_left", "top_right", "bottom_right", "bottom_left"] {
                        style["border_radius_" + edge] = radius
                    }
                }
                let face = try makeBarFace(symbol: "bell", itemBadge: [
                    "text": "999999", "background": magenta, "foreground": green, "style": style,
                ])
                lp.buttonFace = { _ in face }
                lp.apply(wireBatch([
                    ["op": "create", "id": 100, "kind": "view", "props": ["semanticTag": "header"]],
                    ["op": "create", "id": 1, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "Inbox"]],
                    ["op": "children", "id": 100, "ids": [1]],
                    ["op": "roots", "ids": [100]],
                ]))
                let route = RouteController(try XCTUnwrap(lp.views[100]))
                let nav = UINavigationController(navigationBarClass: RouteNavigationBar.self, toolbarClass: nil)
                nav.setViewControllers([route], animated: false)
                let win = UIWindow(windowScene: scene)
                win.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
                win.traitOverrides.userInterfaceStyle = .light
                win.rootViewController = nav
                win.makeKeyAndVisible()
                defer { win.isHidden = true }
                let item = lp.navigationHost.barItem(HeaderShape.Item(try XCTUnwrap(lp.views[1])), route)
                route.navigationItem.rightBarButtonItems = [item]
                win.updateTraitsIfNeeded(); nav.view.layoutIfNeeded()
                waitFor("6-digit badge laid out") { item.frame(in: nav.navigationBar) != nil }
                waitForMainQueue()
                let fWin = nav.navigationBar.convert(try XCTUnwrap(item.frame(in: nav.navigationBar)), to: win)
                let (shot, origin) = renderBar(win, around: fWin)
                return try XCTUnwrap(renderedColorBounds(in: shot) { r, g, b, _ in
                    (r > 200 && b > 200 && g < 80) || (g > 180 && r < 100 && b < 100)
                }).offsetBy(dx: origin.x, dy: origin.y)
            }
            let sys = try measureLive(radius: nil)
            let r5Live = try measureLive(radius: 5)
            XCTAssertEqual(r5Live.width, sys.width, accuracy: 2.5, "6-digit border-radius=5 width matches UIKit")
            XCTAssertEqual(r5Live.height, sys.height, accuracy: 2.0, "6-digit border-radius=5 height matches UIKit")
        }
    }

    /// #3417 review: pre-26 (`usesNativeBadge == false`) authored symbol badges anchor to the
    /// centered glyph corner matching `composite(onto:)`, reserving `anchorInset` for iOS 26+.
    func testPre26SymbolBadgeWithCornerRadiusAnchorsToGlyphCorner() throws {
        let p = Presenter()
        defer { p.reset() }
        let magenta: [Double] = [255, 0, 255, 255]
        var faces: [UInt32: ButtonFace] = [:]
        faces[1] = try makeBarFace(symbol: "bell", itemBadge: [
            "text": NSNull(), "background": magenta, "style": ["background_color": magenta],
        ])
        faces[2] = try makeBarFace(symbol: "bell", itemBadge: [
            "text": NSNull(), "background": magenta,
            "style": [
                "background_color": magenta,
                "border_radius_top_left": 2, "border_radius_top_right": 2,
                "border_radius_bottom_right": 2, "border_radius_bottom_left": 2,
            ],
        ])
        faces[3] = try makeBarFace(symbol: "bell", itemBadge: [
            "text": "8", "background": magenta, "foreground": [255, 255, 255, 255],
            "style": [
                "background_color": magenta,
                "border_radius_top_left": 2, "border_radius_top_right": 2,
                "border_radius_bottom_right": 2, "border_radius_bottom_left": 2,
            ],
        ])
        p.buttonFace = { faces[$0] ?? ButtonFace() }
        p.apply(wireBatch([
            ["op": "create", "id": 100, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 1, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "A"]],
            ["op": "create", "id": 2, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "B"]],
            ["op": "create", "id": 3, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "C"]],
            ["op": "children", "id": 100, "ids": [1, 2, 3]],
            ["op": "roots", "ids": [100]],
        ]))

        let compShape = HeaderShape.Item(try XCTUnwrap(p.views[1]), usesNativeBadge: false)
        let authoredDot = HeaderShape.Item(try XCTUnwrap(p.views[2]), usesNativeBadge: false)
        let authoredPill = HeaderShape.Item(try XCTUnwrap(p.views[3]), usesNativeBadge: false)
        let ios26Dot = HeaderShape.Item(try XCTUnwrap(p.views[2]), usesNativeBadge: true)
        XCTAssertTrue(compShape.usesCompositedBadge)
        XCTAssertTrue(authoredDot.paintsAuthoredBadge)

        let itemFrame = CGRect(x: 100, y: 20, width: 36, height: 44)
        let viewport = CGRect(x: 0, y: 0, width: 402, height: 874)
        let traits = UITraitCollection(traitsFrom: [UITraitCollection(userInterfaceStyle: .light), UITraitCollection(displayScale: 3)])

        // Where `composite(onto:)` places the 8x8 dot when centered inside `itemFrame`.
        let compImg = try XCTUnwrap(compShape.image(dimmed: false))
        let compDotLocal = try XCTUnwrap(renderedColorBounds(in: compImg) { r, g, b, _ in r > 200 && b > 200 && g < 80 })
        let iconOrigin = CGPoint(x: itemFrame.midX - compImg.size.width / 2, y: itemFrame.midY - compImg.size.height / 2)
        let compDotInItem = compDotLocal.offsetBy(dx: iconOrigin.x, dy: iconOrigin.y)

        let paintedDotLTR = try XCTUnwrap(authoredDot.paintBadge(
            for: itemFrame, visibleBounds: viewport, traits: traits, dimmed: false, rtl: false, barTint: .systemBlue, buttonAccent: nil
        ))
        XCTAssertEqual(paintedDotLTR.frame.midX, compDotInItem.midX, accuracy: 0.8,
                       "pre-26 border-radius=2 dot stays at glyph corner X (not shifted to hit-area corner)")
        XCTAssertEqual(paintedDotLTR.frame.midY, compDotInItem.midY, accuracy: 0.8,
                       "pre-26 border-radius=2 dot stays at glyph corner Y (not shifted to hit-area corner)")
        XCTAssertEqual(paintedDotLTR.frame.size.width, 8, accuracy: 0.1)
        XCTAssertEqual(paintedDotLTR.frame.size.height, 8, accuracy: 0.1)

        // RTL mirrors across `itemFrame.midX` at the glyph corner.
        let paintedDotRTL = try XCTUnwrap(authoredDot.paintBadge(
            for: itemFrame, visibleBounds: viewport, traits: traits, dimmed: false, rtl: true, barTint: .systemBlue, buttonAccent: nil
        ))
        XCTAssertEqual(paintedDotRTL.frame.midX - itemFrame.midX, -(paintedDotLTR.frame.midX - itemFrame.midX), accuracy: 0.1)
        XCTAssertEqual(paintedDotRTL.frame.midY, paintedDotLTR.frame.midY, accuracy: 0.1)

        // Text pill also anchors to the glyph corner (+2 trailing, -2 top, matching `composite(onto:)`).
        let paintedPill = try XCTUnwrap(authoredPill.paintBadge(
            for: itemFrame, visibleBounds: viewport, traits: traits, dimmed: false, rtl: false, barTint: .systemBlue, buttonAccent: nil
        ))
        XCTAssertEqual(paintedPill.frame.maxX, iconOrigin.x + compImg.size.width + 2, accuracy: 0.5)
        XCTAssertEqual(paintedPill.frame.minY, iconOrigin.y - 2, accuracy: 0.5)

        // iOS 26+ still anchors to the hit-area `anchorInset` corner (2.5 pt from itemFrame edges).
        let painted26 = try XCTUnwrap(ios26Dot.paintBadge(
            for: itemFrame, visibleBounds: viewport, traits: traits, dimmed: false, rtl: false, barTint: .systemBlue, buttonAccent: nil
        ))
        XCTAssertEqual(painted26.frame.midX, itemFrame.maxX - 2.5, accuracy: 0.5)
        XCTAssertEqual(painted26.frame.midY, itemFrame.minY + 2.5, accuracy: 0.5)
    }

    /// #3417 review: `aspect-ratio` with automatic width and height transfers opposite-axis
    /// `min`/`max` constraints before finalizing either dimension (CSS Sizing Level 4 §5.2).
    func testAspectRatioTransfersOppositeAxisConstraintsForAutoBadgeAxes() throws {
        let p = Presenter()
        defer { p.reset() }
        let magenta: [Double] = [255, 0, 255, 255]
        let itemFrame = CGRect(x: 180, y: 8, width: 36, height: 36)
        let viewport = CGRect(x: 0, y: 0, width: 402, height: 874)

        func paintedSize(_ extraStyle: [String: Any]) throws -> CGSize {
            var style: [String: Any] = ["background_color": magenta]
            for (k, v) in extraStyle { style[k] = v }
            let face = try makeBarFace(symbol: "bell", itemBadge: [
                "text": NSNull(), "background": magenta, "style": style,
            ])
            p.buttonFace = { _ in face }
            p.apply(wireBatch([
                ["op": "create", "id": 100, "kind": "view", "props": ["semanticTag": "header"]],
                ["op": "create", "id": 1, "kind": "control", "handlers": ["press"], "props": ["type": "button", "accessibilityLabel": "Dot"]],
                ["op": "children", "id": 100, "ids": [1]],
                ["op": "roots", "ids": [100]],
            ]))
            let badge = try XCTUnwrap(HeaderShape.Item(try XCTUnwrap(p.views[1])).itemBadge)
            return try XCTUnwrap(badge.paint(
                for: itemFrame, visibleBounds: viewport, tint: .systemBlue,
                dimmed: false, dark: false, rtl: false, scale: 3, usesSystemBadge: true
            )).frame.size
        }

        let sq = try paintedSize(["aspect_ratio": [1.0, 0.0], "min_width": 18, "min_height": 30])
        XCTAssertEqual(sq.width, 30, accuracy: 0.1, "min-height=30 transfers through aspect-ratio=1 to width=30")
        XCTAssertEqual(sq.height, 30, accuracy: 0.1)

        let wide = try paintedSize(["aspect_ratio": [2.0, 0.0], "min_width": 10, "min_height": 20])
        XCTAssertEqual(wide.width, 40, accuracy: 0.1, "min-height=20 transfers through aspect-ratio=2 to width=40")
        XCTAssertEqual(wide.height, 20, accuracy: 0.1)

        let capped = try paintedSize(["aspect_ratio": [1.0, 0.0], "max_height": 12])
        XCTAssertEqual(capped.width, 12, accuracy: 0.1, "max-height=12 transfers through aspect-ratio=1 to width=12")
        XCTAssertEqual(capped.height, 12, accuracy: 0.1)

        let ownMaxWins = try paintedSize(["aspect_ratio": [1.0, 0.0], "max_width": 24, "min_height": 30])
        XCTAssertEqual(ownMaxWins.width, 24, accuracy: 0.1, "own max-width bounds transferred min-height")
        XCTAssertEqual(ownMaxWins.height, 30, accuracy: 0.1)

        let ownMinWins = try paintedSize(["aspect_ratio": [1.0, 0.0], "min_width": 30, "max_height": 20])
        XCTAssertEqual(ownMinWins.width, 30, accuracy: 0.1, "own min-width beats transferred max-height")
        XCTAssertEqual(ownMinWins.height, 20, accuracy: 0.1)
    }
}
#endif
