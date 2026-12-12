#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactGradients
@testable import ExactNavigation

final class TintEdgesIOSTests: XCTestCase {
    private var window: UIWindow!
    private var controller: UIViewController!
    private var session: ExactSession!
    private let tint: [String: Any] = ["sys": "@tint", "c": [0, 122, 255, 255]]
    private let red = UIColor(red: 1, green: 0, blue: 0, alpha: 1)
    private let green = UIColor(red: 0, green: 1, blue: 0, alpha: 1)

    override func tearDown() {
        session?.destroy(); session = nil
        window?.isHidden = true; window = nil; controller = nil
        super.tearDown()
    }

    private func mount() -> Presenter {
        session = ExactApp.shared.makeSession(label: "tint-edges-\(UUID().uuidString)")
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        window = scene.map(UIWindow.init(windowScene:)) ?? UIWindow()
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
        window.overrideUserInterfaceStyle = .light
        window.tintColor = .blue
        controller = UIViewController()
        window.rootViewController = controller
        let p = session.presenter
        p.viewport.frame = window.bounds
        controller.view.addSubview(p.viewport)
        window.makeKeyAndVisible()
        return p
    }

    private func alert(_ body: () throws -> Void) rethrows {
        let alert = UIAlertController(title: "Pause", message: nil, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "OK", style: .default))
        var shown = false
        controller.present(alert, animated: false) { shown = true }
        waitFor("the alert is presented") { shown }
        try body()
        var dismissed = false
        controller.dismiss(animated: false) { dismissed = true }
        waitFor("the alert is dismissed") { dismissed }
    }

    private func pixel(_ view: UIView, x: Double = 0.5) throws -> [Double] {
        view.layoutIfNeeded()
        let w = Int(ceil(view.bounds.width)), h = Int(ceil(view.bounds.height))
        var bytes = [UInt8](repeating: 0, count: w * h * 4)
        let context = try XCTUnwrap(CGContext(data: &bytes, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        view.layer.render(in: context)
        let at = ((h / 2) * w + Int(Double(w) * x)) * 4
        let alpha = Double(bytes[at + 3])
        XCTAssertGreaterThan(alpha, 0, "the sampled pixel is painted")
        return (0..<3).map { Double(bytes[at + $0]) * 255 / max(1, alpha) } + [alpha]
    }

    private func assertColor(_ got: [Double], _ expected: UIColor, alpha: Double = 255,
                             file: StaticString = #filePath, line: UInt = #line) {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        XCTAssertTrue(expected.getRed(&r, green: &g, blue: &b, alpha: &a), file: file, line: line)
        for (value, want) in zip(got, [Double(r) * 255, Double(g) * 255, Double(b) * 255, alpha]) {
            XCTAssertEqual(value, want, accuracy: 3, file: file, line: line)
        }
    }

    // An original image retains a tint-derived colour, resolved in its image view's traits.
    // This is the UIKit oracle for the page symbols below.
    func testOriginalImagesResolveTintDerivedInkWithoutForcingNormal() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "an alert needs a scene window") }
        _ = mount()
        let parent = UIView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        parent.tintColor = red
        controller.view.addSubview(parent)
        let glyph = try XCTUnwrap(UIImage(systemName: "square.fill"))
        let images = [UIColor.tintColor, UIColor.tintColor.withAlphaComponent(0.2), green].enumerated().map { i, ink in
            let view = UIImageView(image: glyph.withTintColor(ink, renderingMode: .alwaysOriginal))
            view.frame = CGRect(x: i * 30, y: 0, width: 24, height: 24)
            parent.addSubview(view)
            return view
        }
        func check() throws {
            let current = parent.tintColor.resolvedColor(with: parent.traitCollection)
            assertColor(try pixel(images[0]), current, alpha: Double(current.cgColor.alpha) * 255)
            assertColor(try pixel(images[1]), current, alpha: 51)
            assertColor(try pixel(images[2]), green)
            for image in images { XCTAssertEqual(image.tintAdjustmentMode, parent.tintAdjustmentMode) }
        }
        try check()
        try alert { XCTAssertEqual(parent.tintAdjustmentMode, .dimmed); try check() }
        try check()
    }

    func testButtonFaceColoursUseTheThemeAndEmbedderTint() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "an alert needs a scene window") }
        let p = mount()
        var face = ButtonFace()
        face.title = "Go"; face.subtitle = "Now"; face.symbol = "square.fill"
        face.style = "gray"; face.ios = "gray"; face.iosBefore26 = "gray"
        face.rows.title = ["text_color": .object(["sys": .string("@tint"), "c": .array([0, 122, 255, 255].map { .number(Double($0)) })])]
        face.rows.subtitle = face.rows.title
        face.rows.symbol = ["tint_color": face.rows.title["text_color"]!]
        p.buttonFace = { _ in face }
        p.viewport.tintColor = green
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "control", "props": ["type": "button", "disabled": "true"], "style": ["appearance": "auto"]],
            ["op": "frame", "id": 1, "x": 0, "y": 100, "w": 160, "h": 70], ["op": "roots", "ids": [1]],
        ]))
        func check(_ ink: UIColor) throws {
            p.controls.sync()
            let button = try XCTUnwrap(p.controls.controls[1] as? NativeButtonIOS)
            let config = try XCTUnwrap(button.configuration)
            let foreground = try XCTUnwrap(config.baseForegroundColor).resolvedColor(with: button.traitCollection)
            var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
            XCTAssertTrue(foreground.getRed(&r, green: &g, blue: &b, alpha: &a))
            assertColor([r, g, b, a].map { Double($0) * 255 }, ink)
            let image = UIImageView(image: config.image); image.frame.size = CGSize(width: 24, height: 24)
            button.addSubview(image)
            defer { image.removeFromSuperview() }
            assertColor(try pixel(image), ink)
        }
        try check(green)
        try alert {
            p.apply(wireBatch([["op": "props", "id": 1, "set": ["accessibilityLabel": "Go now"]]]))
            try check(green)
        }
        try check(green)
        p.viewport.tintColor = nil
        session.apply(wireBatch([["op": "roles", "roles": ["AccentColor": [255, 0, 0, 255]]]]))
        try check(red)
        try alert { try check(red) }
        try check(red)
    }

    func testGradientTintStopsDimAndRecoverWithoutChangingExplicitStops() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "an alert needs a scene window") }
        let p = mount()
        p.viewport.tintColor = red
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["background_image": [
                "tint": "linear-gradient(to right, AccentColor 0%, AccentColor 50%, #00ff00 50%, #00ff00 100%)", "sys": "@tint",
                "linear": 90, "stops": [0, 0, 0, 255, 255, 1, 0, 0, 255, 255]]]],
            ["op": "frame", "id": 1, "x": 0, "y": 150, "w": 100, "h": 50], ["op": "roots", "ids": [1]],
        ]))
        let node = try XCTUnwrap(p.views[1])
        func check() throws {
            node.layer.displayIfNeeded()
            let current = node.tintAdjustmentMode == .dimmed ? dimmed(red) : red
            let stops = try XCTUnwrap(Gradient(node.style["background_image"], tint: node.gradientTint)).stops(dark: false)
            XCTAssertGreaterThanOrEqual(stops.0.count, 4)
            for (at, color) in zip(stops.0, stops.1) {
                if at < 0.5, let c = color.components {
                    assertColor(c.map { Double($0) * 255 }, current, alpha: Double(current.cgColor.alpha) * 255)
                }
            }
            let reference = UIView(frame: node.bounds), ramp = CAGradientLayer()
            ramp.frame = reference.bounds
            ramp.startPoint = CGPoint(x: 0, y: 0.5); ramp.endPoint = CGPoint(x: 1, y: 0.5)
            ramp.locations = [0, 0.5, 0.5, 1]
            ramp.colors = [current.cgColor, current.cgColor, green.cgColor, green.cgColor]
            reference.layer.addSublayer(ramp)
            for x in [0.25, 0.75] {
                for (got, want) in zip(try pixel(node, x: x), try pixel(reference, x: x)) {
                    XCTAssertEqual(got, want, accuracy: 3, "the gradient matches UIKit at \(x), adjustment \(node.tintAdjustmentMode.rawValue)")
                }
            }
        }
        try check()
        try alert { XCTAssertEqual(node.tintAdjustmentMode, .dimmed); try check() }
        try check()
    }

    /// A badge's face dims only its tint parts while UIKit dims tints (its
    /// fill here, not its green symbol), and recovers; a plain symbol beside
    /// words takes the bar's ink.
    func testBarFacesDimOnlyTheirTintPartsAndRecover() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "an alert needs a scene window") }
        let p = mount()
        p.viewport.tintColor = red
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press"], "props": ["accessibilityLabel": "Me"]],
            ["op": "create", "id": 3, "kind": "view", "style": ["background_color": tint, "width": 24, "height": 24]],
            ["op": "create", "id": 4, "kind": "image", "props": ["imageSource": "symbol:sf/square.fill", "symbolName": "square.fill"],
             "style": ["font_size": 24, "text_color": [0, 255, 0, 255], "written": ["text_color"]]],
            ["op": "create", "id": 5, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 6, "kind": "text", "props": ["text": "Go"],
             "style": ["font_size": 24, "written": ["font_size"]]],
            ["op": "create", "id": 7, "kind": "image", "props": ["imageSource": "symbol:sf/square.fill", "symbolName": "square.fill"],
             "style": ["font_size": 24]],
            ["op": "children", "id": 5, "ids": [6, 7]],
            ["op": "children", "id": 3, "ids": [4]], ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 1, "ids": [2, 5]], ["op": "roots", "ids": [1]],
        ]))
        let route = RouteController(try XCTUnwrap(p.views[1]))
        let nav = p.navigationHost.makeNavigation(first: nil)
        nav.setViewControllers([route], animated: false)
        let item = try XCTUnwrap(p.navigationHost.barItems([HeaderShape.Item(try XCTUnwrap(p.views[2]))], route).first)
        let uncoloured = try XCTUnwrap(p.navigationHost.barItems([HeaderShape.Item(try XCTUnwrap(p.views[5]))], route).first)
        route.navigationItem.rightBarButtonItems = [item, uncoloured]
        window.rootViewController = nav
        controller = route
        nav.view.layoutIfNeeded()
        func check() throws {
            let image = UIImageView(image: try XCTUnwrap(item.image, "the badge's face"))
            let current = nav.navigationBar.tintAdjustmentMode == .dimmed ? dimmed(red) : red
            assertColor(try pixel(image, x: 0.15), current, alpha: Double(current.cgColor.alpha) * 255)
            assertColor(try pixel(image, x: 0.5), green)
            let plain = UIImageView(image: try XCTUnwrap(uncoloured.image))
            var ink = current
            if #available(iOS 26.0, *) { ink = UIColor.label.resolvedColor(with: nav.traitCollection) }
            assertColor(try symbolInkChannels(plain, original: true), ink, alpha: Double(ink.cgColor.alpha) * 255)
        }
        try check()
        try alert { XCTAssertEqual(nav.navigationBar.tintAdjustmentMode, .dimmed); try check() }
        try check()
    }

    // A theme's `AccentColor = "color(display-p3 1 0 0)"` is the view's tint; the stop keeps it
    // unclipped, as the session's CSS beside it paints.
    func testGradientTintStopsKeepAWideAccent() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "an alert needs a scene window") }
        let p = mount()
        let wide = UIColor(displayP3Red: 1, green: 0, blue: 0, alpha: 1)
        p.viewport.tintColor = wide
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["background_image": [
                "css": "linear-gradient(90deg, color(display-p3 1 0 0) 0px, color(display-p3 1 0 0) 100px)",
                "tint": "linear-gradient(90deg in oklab, AccentColor 0px, AccentColor 100px)", "sys": "@tint"]]],
            // The session's colours alone, as a snapshot paints them: the oracle for the undimmed accent.
            ["op": "create", "id": 2, "kind": "view", "style": ["background_image": [
                "css": "linear-gradient(90deg, color(display-p3 1 0 0) 0px, color(display-p3 1 0 0) 100px)"]]],
            ["op": "frame", "id": 1, "x": 0, "y": 150, "w": 100, "h": 50],
            ["op": "frame", "id": 2, "x": 0, "y": 250, "w": 100, "h": 50], ["op": "roots", "ids": [1, 2]],
        ]))
        let node = try XCTUnwrap(p.views[1]), session = try XCTUnwrap(p.views[2])
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.extendedSRGB))
        func check() throws {
            node.layer.displayIfNeeded()
            let current = node.tintAdjustmentMode == .dimmed ? dimmed(wide) : wide
            let want = try XCTUnwrap(current.cgColor.converted(to: space, intent: .defaultIntent, options: nil)?.components)
            let stops = try XCTUnwrap(Gradient(node.style["background_image"], tint: node.gradientTint)).stops(dark: false)
            XCTAssertFalse(stops.1.isEmpty)
            for color in stops.1 {
                let got = try XCTUnwrap(color.converted(to: space, intent: .defaultIntent, options: nil)?.components)
                for (g, w) in zip(got, want) { XCTAssertEqual(Double(g), Double(w), accuracy: 0.01, "\(got) against \(want)") }
            }
            guard node.tintAdjustmentMode != .dimmed else { return }
            session.layer.displayIfNeeded()
            for (got, want) in zip(try p3Pixel(node), try p3Pixel(session)) {
                XCTAssertEqual(Double(got), Double(want), accuracy: 2, "the tint paints as the session's colours do")
            }
        }
        try check()
        XCTAssertGreaterThan(try XCTUnwrap(Gradient(node.style["background_image"], tint: node.gradientTint)?.stops(dark: false).1.first?
            .converted(to: space, intent: .defaultIntent, options: nil)?.components?.first), 1.05, "outside sRGB")
        try alert { XCTAssertEqual(node.tintAdjustmentMode, .dimmed); try check() }
        try check()
    }

    /// The centre pixel in Display P3, 8 bits a channel.
    private func p3Pixel(_ view: UIView) throws -> [UInt8] {
        view.layoutIfNeeded()
        let w = Int(ceil(view.bounds.width)), h = Int(ceil(view.bounds.height))
        var bytes = [UInt8](repeating: 0, count: w * h * 4)
        let context = try XCTUnwrap(CGContext(data: &bytes, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
            space: CGColorSpace(name: CGColorSpace.displayP3)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        view.layer.render(in: context)
        let at = ((h / 2) * w + w / 2) * 4
        return Array(bytes[at..<at + 4])
    }

    // A button whose one box is filled in the tint is a badge face, baked into its item's image.
    func testBarBadgeFacesDimTheirTintAndRecover() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "an alert needs a scene window") }
        let p = mount()
        p.viewport.tintColor = red
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 3, "kind": "view", "style": ["background_color": tint]],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "A"], "style": ["text_color": [0, 255, 0, 255]]],
            ["op": "children", "id": 3, "ids": [4]], ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
        ]))
        let route = RouteController(try XCTUnwrap(p.views[1]))
        let nav = p.navigationHost.makeNavigation(first: nil)
        nav.setViewControllers([route], animated: false)
        let shape = HeaderShape.Item(try XCTUnwrap(p.views[2]))
        XCTAssertNotNil(shape.badge, "the box is the item's badge")
        let item = try XCTUnwrap(p.navigationHost.barItems([shape], route).first)
        route.navigationItem.rightBarButtonItems = [item]
        window.rootViewController = nav
        controller = route
        nav.view.layoutIfNeeded()
        func check(_ item: UIBarButtonItem) throws {
            let image = UIImageView(image: try XCTUnwrap(item.image)); image.frame.size = CGSize(width: 36, height: 36)
            let current = nav.navigationBar.tintAdjustmentMode == .dimmed ? dimmed(red) : red
            assertColor(try pixel(image, x: 0.1), current, alpha: Double(current.cgColor.alpha) * 255)
        }
        try check(item)
        var made = item
        try alert {
            XCTAssertEqual(nav.navigationBar.tintAdjustmentMode, .dimmed)
            try check(item)
            // Made while the tint is dimmed: drawn dimmed from the first.
            route.barItemsMade[2] = nil
            made = try XCTUnwrap(p.navigationHost.barItems([shape], route).first)
            XCTAssertFalse(made === item)
            route.navigationItem.rightBarButtonItems = [made]
            try check(made)
        }
        try check(made)
    }

    // A title's avatar is a badge face in the title's image view, and the title hears the tint change itself.
    func testATitlesAvatarDimsItsTintAndRecovers() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "an alert needs a scene window") }
        let p = mount()
        window.tintColor = red
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "view", "style": ["background_color": tint]],
            ["op": "create", "id": 5, "kind": "image", "props": ["imageSource": "symbol:sf/square.fill", "symbolName": "square.fill"],
             "style": ["text_color": [0, 255, 0, 255], "written": ["text_color"]]],
            ["op": "create", "id": 6, "kind": "text", "props": ["accessibilityRole": "heading", "text": "Chat"]],
            ["op": "children", "id": 4, "ids": [5]], ["op": "children", "id": 3, "ids": [4, 6]], ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
        ]))
        let route = RouteController(try XCTUnwrap(p.views[1]))
        let nav = p.navigationHost.makeNavigation(first: nil)
        nav.setViewControllers([route], animated: false)
        window.rootViewController = nav
        controller = route
        nav.view.layoutIfNeeded()
        func group(fill: Any) throws -> HeaderTitle {
            p.apply(wireBatch([["op": "style", "id": 4, "style": ["background_color": fill]]]))
            return try XCTUnwrap(HeaderTitle(header: try XCTUnwrap(p.views[2]), heading: try XCTUnwrap(p.views[6]), tap: nil, apart: []))
        }
        // The same red, written as a colour: no part of it is the tint.
        let literal = try group(fill: [255, 0, 0, 255]), tinted = try group(fill: tint)
        func show() -> HeaderTitleView {
            let title = HeaderTitleView(host: p.navigationHost)
            title.update(tinted, title: "Chat")
            route.navigationItem.titleView = title
            nav.view.layoutIfNeeded()
            waitFor("the bar holds the title, laid out") { title.window != nil && title.avatar.bounds.width > 0 }
            return title
        }
        var title = show()
        func check(dimmed expected: Bool, fill: UIColor? = nil) throws {
            XCTAssertEqual(title.tintAdjustmentMode == .dimmed, expected)
            let fill = fill ?? (expected ? dimmed(red) : red)
            assertColor(try pixel(title.avatar, x: 0.1), fill, alpha: Double(fill.cgColor.alpha) * 255)
            assertColor(try pixel(title.avatar, x: 0.5), green)
        }
        try check(dimmed: false)
        try alert {
            try check(dimmed: true)
            title.update(literal, title: "Chat")
            try check(dimmed: true, fill: red)
            // Updated while the tint is dimmed: drawn dimmed, for a face that differs only in which parts are the tint.
            title.update(tinted, title: "Chat")
            try check(dimmed: true)
            // Made while the tint is dimmed: drawn dimmed once the bar holds it.
            title = show()
            try check(dimmed: true)
        }
        try check(dimmed: false)
    }

    // The heading is a label and the avatar an original bitmap: both draw the tint of the bar they are in,
    // or the accent written at or above them below their route.
    func testATitlesHeadingAndAvatarFollowTheBarAndTheirAuthoredAccent() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "an alert needs a scene window") }
        let p = mount()
        // The avatar's fill is `Highlight`, a fifth of the tint, and the symbol over it the tint.
        let highlight: [String: Any] = ["sys": "@tint/0.2", "c": [0, 122, 255, 51]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "view", "style": ["background_color": highlight]],
            ["op": "create", "id": 5, "kind": "image", "props": ["imageSource": "symbol:sf/square.fill", "symbolName": "square.fill"],
             "style": ["text_color": tint, "written": ["text_color"]]],
            ["op": "create", "id": 6, "kind": "text", "props": ["accessibilityRole": "heading", "text": "Chat"],
             "style": ["text_color": tint, "written": ["text_color"]]],
            ["op": "children", "id": 4, "ids": [5]], ["op": "children", "id": 3, "ids": [4, 6]], ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
        ]))
        let route = RouteController(try XCTUnwrap(p.views[1]))
        let nav = p.navigationHost.makeNavigation(first: nil)
        nav.setViewControllers([route], animated: false)
        window.rootViewController = nav
        controller = route
        let header = try XCTUnwrap(p.views[2]), heading = try XCTUnwrap(p.views[6])
        let title = HeaderTitleView(host: p.navigationHost)
        func update() throws {
            let group = try XCTUnwrap(HeaderTitle(header: header, heading: heading, tap: nil, apart: []))
            title.update(group, title: "Chat", ink: try XCTUnwrap(heading.ownUIColor("text_color")))
        }
        func write(_ id: Int, _ style: [String: Any]) throws {
            p.apply(wireBatch([["op": "style", "id": id, "style": style]]))
            try update()
        }
        try update()
        route.navigationItem.titleView = title
        nav.view.layoutIfNeeded()
        waitFor("the bar holds the title, laid out") { title.window != nil && title.avatar.bounds.width > 0 }

        func check(_ avatar: UIColor, heading: UIColor? = nil, symbol: UIColor? = nil, file: StaticString = #filePath, line: UInt = #line) throws {
            let avatar = avatar.resolvedColor(with: title.traitCollection), heading = heading ?? avatar, symbol = symbol ?? avatar
            let ink = title.title.textColor.resolvedColor(with: title.title.traitCollection)
            var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
            XCTAssertTrue(ink.getRed(&r, green: &g, blue: &b, alpha: &a), file: file, line: line)
            assertColor([r, g, b, a].map { Double($0) * 255 }, heading, alpha: Double(heading.cgColor.alpha) * 255, file: file, line: line)
            // The fill takes its share as the tint's alpha, as `UIColor.tintColor.withAlphaComponent` does.
            let alpha = Double(symbol.cgColor.alpha)
            assertColor(try pixel(title.avatar, x: 0.1), avatar, alpha: 51, file: file, line: line)
            assertColor(try pixel(title.avatar, x: 0.5), symbol, alpha: (alpha + 0.2 * (1 - alpha)) * 255, file: file, line: line)
        }
        try check(try XCTUnwrap(window.tintColor))
        // A tint the bar is given, as a hatch gives one, in dark too: a bitmap follows no trait.
        p.navigationHost.hatching(nav) { nav.navigationBar.tintColor = .systemIndigo }
        try check(.systemIndigo)
        window.overrideUserInterfaceStyle = .dark
        waitFor("the title is in dark") { title.traitCollection.userInterfaceStyle == .dark }
        try check(.systemIndigo)
        window.overrideUserInterfaceStyle = .light
        waitFor("the title is in light") { title.traitCollection.userInterfaceStyle == .light }
        nav.navigationBar.tintColor = green
        try check(green)
        // The route's accent is the bar's to take, which the hatch's tint replaces: no accent of the title's own.
        try write(1, ["accent_color": [255, 0, 255, 255], "written": ["accent_color"]])
        try check(green)
        // A row the group only carries, as a control carries what it inherits, is none either.
        try write(3, ["accent_color": [255, 0, 0, 255]])
        try check(green)
        // Written on the heading alone, it is the heading's, and taken back with the row.
        try write(6, ["text_color": tint, "accent_color": [255, 0, 0, 255], "written": ["text_color", "accent_color"]])
        try check(green, heading: red)
        try write(6, ["text_color": tint, "written": ["text_color"]])
        try check(green)
        // Written on the header, below the route, it is the heading's and the avatar's.
        try write(2, ["accent_color": [[255, 0, 0, 255], [0, 0, 255, 128]], "written": ["accent_color"]])
        try check(red)
        try alert {
            XCTAssertEqual(title.tintAdjustmentMode, .dimmed)
            try check(dimmed(red))
        }
        try check(red)
        // It is resolved where the title draws, in dark, not where its nodes are, out of the window in light.
        window.overrideUserInterfaceStyle = .dark
        waitFor("the title is in dark") { title.traitCollection.userInterfaceStyle == .dark }
        try check(UIColor(red: 0, green: 0, blue: 1, alpha: 128 / 255))
        // The symbol's own accent is the symbol's alone.
        try write(5, ["text_color": tint, "accent_color": [0, 255, 0, 255], "written": ["text_color", "accent_color"]])
        try check(UIColor(red: 0, green: 0, blue: 1, alpha: 128 / 255), symbol: green)
    }

    private func dimmed(_ color: UIColor) -> UIColor {
        let view = UIView(); view.tintColor = color; view.tintAdjustmentMode = .dimmed
        return view.tintColor
    }

    func testPathInkSurvivesLayoutAtItsNaturalAndFittedSizes() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "an alert needs a scene window") }
        let p = mount()
        p.viewport.tintColor = red
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "image", "props": ["imageSource": "symbol:icon", "symbolName": "",
                "symbolPath": "M 2 2 L 22 2 L 22 22 L 2 22 Z", "symbolViewBox": "0 0 24 24"],
             "style": ["font_size": 24, "text_color": [0, 255, 0, 255], "object_fit": "none"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["imageSource": "symbol:icon", "symbolName": "",
                "symbolPath": "M 2 2 L 22 2 L 22 22 L 2 22 Z", "symbolViewBox": "0 0 24 24"],
             "style": ["font_size": 24, "text_color": ["sys": "@tint/0.2", "c": [255, 0, 0, 51]]]],
            ["op": "frame", "id": 1, "x": 0, "y": 100, "w": 44, "h": 44],
            ["op": "frame", "id": 2, "x": 100, "y": 100, "w": 24, "h": 24], ["op": "roots", "ids": [1, 2]],
        ]))
        let node = try XCTUnwrap(p.views[1]), share = try XCTUnwrap(p.views[2])
        func check() throws {
            let current = node.tintAdjustmentMode == .dimmed ? dimmed(red) : red
            assertColor(try symbolInkChannels(share, original: true), current, alpha: 51)
            for fit in ["none", "contain", "cover", "scale-down"] {
                p.apply(wireBatch([["op": "style", "id": 1, "style": ["font_size": 24,
                    "text_color": [0, 255, 0, 255], "object_fit": fit]]]))
                for side in [44, 64, 24] {
                    p.apply(wireBatch([["op": "frame", "id": 1, "x": 0, "y": 100, "w": side, "h": side]]))
                    node.layoutSymbol()
                    assertColor(try pixel(node), green)
                    XCTAssertEqual(node.symbolLayer?.renderedImage?.renderingMode, .alwaysOriginal)
                }
            }
        }
        try check()
        try alert { XCTAssertEqual(node.tintAdjustmentMode, .dimmed); try check() }
        try check()
    }

    func testResolvedConicPlacementIncludesTheGradientBoxOrigin() throws {
        let gradient = try XCTUnwrap(Gradient(["conic": [0, 50, 0, 50, 0], "arc": [50, 50, 0],
            "stops": [0, 255, 0, 0, 255, 1, 255, 255, 255, 255]] as BatchValue))
        XCTAssertEqual(gradient.placement(in: CGRect(x: 10, y: 10, width: 100, height: 100)), .conic(CGPoint(x: 60, y: 60), 0))
    }

    func testExplicitSymbolInkLeavesTintAdjustmentToItsOwner() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "an alert needs a scene window") }
        let p = mount()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "image", "props": ["imageSource": "symbol:sf/square.fill", "symbolName": "square.fill"],
             "style": ["font_size": 24, "text_color": [0, 255, 0, 255], "written": ["text_color"], "tint_adjustment": "dimmed"]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 24, "h": 24], ["op": "roots", "ids": [1]],
        ]))
        let node = try XCTUnwrap(p.views[1])
        func check() throws {
            XCTAssertTrue(node.hasSymbol)
            XCTAssertEqual(node.tintAdjustmentMode, .dimmed, "explicit ink must not override the owner's mode")
            assertColor(try pixel(node), green)
        }
        try check()
        try alert { try check() }
        try check()
    }

    /// `BadgeFace.init(box:)` draws the symbol when a box holds both a text and a symbol, so `ink`
    /// must come from the symbol rather than an earlier text in the box.
    func testBadgeFaceReadsInkFromSymbolOverPrecedingText() throws {
        let p = mount()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["background_color": [0, 0, 0, 255]]],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "A"], "style": ["text_color": [255, 0, 0, 255]]],
            ["op": "create", "id": 3, "kind": "image", "props": ["imageSource": "symbol:sf/square.fill", "symbolName": "square.fill"],
             "style": ["text_color": [0, 255, 0, 255]]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
        ]))
        let face = try XCTUnwrap(BadgeFace(box: try XCTUnwrap(p.views[1])))
        XCTAssertEqual(face.symbol, "square.fill")
        XCTAssertEqual(face.light[1].map { Int($0.rounded()) }, [0, 255, 0, 255],
                       "the symbol draws in the symbol's green colour, not the preceding text's red")
    }

    /// A title glyph coloured in the tint (`tint_color: AccentColor`, inheriting the bar's tint or
    /// carrying its own authored accent below the route) dims with UIKit behind an alert and returns
    /// once the alert closes.
    func testATitleGlyphInTheTintDimsBehindAnAlert() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "an alert needs a scene window") }
        let p = mount()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 3, "kind": "view", "style": ["display": "flex", "flex_direction": "row"]],
            ["op": "create", "id": 4, "kind": "image", "props": ["imageSource": "symbol:sf/star.fill", "symbolName": "star.fill"],
             "style": ["tint_color": tint, "written": ["tint_color"]]],
            ["op": "create", "id": 5, "kind": "text", "props": ["accessibilityRole": "heading", "text": "Chat"]],
            ["op": "create", "id": 6, "kind": "image", "props": ["imageSource": "symbol:sf/bolt.fill", "symbolName": "bolt.fill"],
             "style": ["tint_color": tint, "accent_color": [0, 255, 0, 255], "written": ["tint_color", "accent_color"]]],
            ["op": "children", "id": 3, "ids": [4, 5, 6]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
        ]))
        let route = RouteController(try XCTUnwrap(p.views[1]))
        let nav = p.navigationHost.makeNavigation(first: nil)
        nav.setViewControllers([route], animated: false)
        window.rootViewController = nav
        controller = route
        nav.navigationBar.tintColor = red
        let header = try XCTUnwrap(p.views[2]), heading = try XCTUnwrap(p.views[5])
        let group = try XCTUnwrap(HeaderTitle(header: header, heading: heading, tap: nil, apart: []))
        XCTAssertEqual(group.titleGlyphs.count, 2)
        XCTAssertEqual(group.titleGlyphs[0].tintShare, 1)
        XCTAssertEqual(group.titleGlyphs[1].tintShare, 1)
        let title = HeaderTitleView(host: p.navigationHost)
        title.update(group, title: "Chat")
        route.navigationItem.titleView = title
        nav.view.layoutIfNeeded()
        waitFor("the title is in the bar") { title.window != nil && title.title.attributedText != nil }

        func glyphColor(at index: Int) throws -> [Double] {
            let attr = try XCTUnwrap(title.title.attributedText)
            let c = try XCTUnwrap(attr.attribute(.foregroundColor, at: index, effectiveRange: nil) as? UIColor)
                .resolvedColor(with: title.title.traitCollection)
            var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
            XCTAssertTrue(c.getRed(&r, green: &g, blue: &b, alpha: &a))
            return [r, g, b, a].map { Double($0) * 255 }
        }
        let trailingIndex = try XCTUnwrap(title.title.attributedText).length - 1
        assertColor(try glyphColor(at: 0), red)
        assertColor(try glyphColor(at: trailingIndex), green)
        try alert {
            XCTAssertEqual(title.tintAdjustmentMode, .dimmed)
            let dimmedRed = dimmed(red), dimmedGreen = dimmed(green)
            assertColor(try glyphColor(at: 0), dimmedRed, alpha: Double(dimmedRed.cgColor.alpha) * 255)
            assertColor(try glyphColor(at: trailingIndex), dimmedGreen, alpha: Double(dimmedGreen.cgColor.alpha) * 255)
        }
        assertColor(try glyphColor(at: 0), red)
        assertColor(try glyphColor(at: trailingIndex), green)
    }

    // A dialog sheet's navigation bar is outside `registerStack`: its badge faces dim behind an
    // alert presented over the sheet and recover once the alert dismisses.
    func testDialogSheetBarBadgesDimBehindAnAlertAndRecover() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "a sheet and alert need a scene window") }
        let p = mount()
        window.tintColor = red
        p.viewport.tintColor = red
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ["op": "create", "id": 2, "kind": "view",
             "props": ["id": "sheet-badge", "semanticTag": "dialog", "accessibilityRole": "dialog", "accessibilityLabelledBy": "sheet-title"],
             "style": ["accent_color": [255, 0, 0, 255]]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 200.0, "w": 400.0, "h": 240.0],
            ["op": "create", "id": 30, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "frame", "id": 30, "x": 0.0, "y": 0.0, "w": 400.0, "h": 44.0],
            ["op": "create", "id": 32, "kind": "text", "props": ["text": "Details", "id": "sheet-title", "accessibilityRole": "heading"]],
            ["op": "frame", "id": 32, "x": 100.0, "y": 10.0, "w": 200.0, "h": 24.0],
            ["op": "create", "id": 33, "kind": "button", "handlers": ["press"]],
            ["op": "frame", "id": 33, "x": 340.0, "y": 4.0, "w": 40.0, "h": 36.0],
            ["op": "create", "id": 34, "kind": "view", "style": ["background_color": tint]],
            ["op": "create", "id": 35, "kind": "text", "props": ["text": "A"], "style": ["text_color": [0, 255, 0, 255]]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Body"]],
            ["op": "frame", "id": 3, "x": 20.0, "y": 60.0, "w": 360.0, "h": 24.0],
            ["op": "children", "id": 34, "ids": [35]], ["op": "children", "id": 33, "ids": [34]],
            ["op": "children", "id": 30, "ids": [32, 33]], ["op": "children", "id": 2, "ids": [30, 3]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
        ]))
        defer {
            p.menus.reset()
            waitFor("the dialog sheet is dismissed") { self.controller.presentedViewController == nil && !p.menus.inTransition }
        }
        p.dialogCommand("showModal", "sheet-badge")
        waitFor("the dialog sheet is presented") { self.controller.presentedViewController?.viewIfLoaded?.window != nil && !p.menus.inTransition }
        let sheetNav = try XCTUnwrap(controller.presentedViewController as? UINavigationController)
        sheetNav.view.tintColor = red
        let bar = try XCTUnwrap(p.navigationHost.dialogBars[2])
        let item = try XCTUnwrap(bar.barItemsMade[33]?.bar)
        func check(_ item: UIBarButtonItem, expectedDimmed: Bool) throws {
            let image = UIImageView(image: try XCTUnwrap(item.image)); image.frame.size = CGSize(width: 36, height: 36)
            let current = expectedDimmed ? dimmed(red) : red
            assertColor(try pixel(image, x: 0.1), current, alpha: Double(current.cgColor.alpha) * 255)
        }
        try check(item, expectedDimmed: false)
        // Dim the sheet's hierarchy as UIKit dims behind an alert over a sheet.
        sheetNav.view.tintAdjustmentMode = .dimmed
        defer { sheetNav.view.tintAdjustmentMode = .automatic }
        XCTAssertEqual(sheetNav.navigationBar.tintAdjustmentMode, .dimmed)
        try check(item, expectedDimmed: true)
        bar.barItemsMade[33] = nil
        let rebuilt = try XCTUnwrap(p.navigationHost.barItems([HeaderShape.Item(try XCTUnwrap(p.views[33]))], bar).first)
        try check(rebuilt, expectedDimmed: true)
        sheetNav.view.tintAdjustmentMode = .automatic
        XCTAssertEqual(sheetNav.navigationBar.tintAdjustmentMode, .normal)
        try check(rebuilt, expectedDimmed: false)
    }

    // A route's bottom toolbar badge dims behind an alert and recovers when dimming ends.
    func testRouteBottomToolbarBadgesDimBehindAnAlertAndRecover() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "an alert needs a scene window") }
        let p = mount()
        window.tintColor = red
        p.viewport.tintColor = red
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 10, "kind": "view", "props": ["accessibilityRole": "toolbar", "toolbarPlacement": "bottom"]],
            ["op": "create", "id": 11, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 12, "kind": "view", "style": ["background_color": tint]],
            ["op": "create", "id": 13, "kind": "text", "props": ["text": "B"], "style": ["text_color": [0, 255, 0, 255]]],
            ["op": "children", "id": 12, "ids": [13]], ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 10, "ids": [11]], ["op": "children", "id": 1, "ids": [10]],
            ["op": "roots", "ids": [1]],
        ]))
        let route = RouteController(try XCTUnwrap(p.views[1]))
        let nav = p.navigationHost.makeNavigation(first: nil)
        nav.setViewControllers([route], animated: false)
        window.rootViewController = nav
        controller = route
        XCTAssertTrue(p.navigationHost.projectBottomToolbar(route, in: nav))
        p.navigationHost.showBottomToolbar(nav, for: route, animated: false)
        nav.view.layoutIfNeeded()
        let item = try XCTUnwrap(route.bottomToolbar?.barItemsMade[11]?.bar)
        func check(_ item: UIBarButtonItem, expectedDimmed: Bool) throws {
            let image = UIImageView(image: try XCTUnwrap(item.image)); image.frame.size = CGSize(width: 36, height: 36)
            let current = expectedDimmed ? dimmed(red) : red
            assertColor(try pixel(image, x: 0.1), current, alpha: Double(current.cgColor.alpha) * 255)
        }
        try check(item, expectedDimmed: false)
        try alert {
            XCTAssertEqual(nav.navigationBar.tintAdjustmentMode, .dimmed)
            try check(item, expectedDimmed: true)
        }
        try check(item, expectedDimmed: false)
    }

    // In a collapsed split, UIKit shows the detail route's bar items in the list stack's bar:
    // dimming the list's bar retints the nested detail's top and bottom toolbar badges.
    func testCollapsedSplitDetailBarBadgesDimWithListBarAndRecover() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "a split and alert need a scene window") }
        let p = mount()
        window.tintColor = red
        p.viewport.tintColor = red
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 20, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 21, "kind": "view", "style": ["background_color": tint]],
            ["op": "create", "id": 22, "kind": "text", "props": ["text": "D"], "style": ["text_color": [0, 255, 0, 255]]],
            ["op": "create", "id": 30, "kind": "view", "props": ["accessibilityRole": "toolbar", "toolbarPlacement": "bottom"]],
            ["op": "create", "id": 31, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 32, "kind": "view", "style": ["background_color": tint]],
            ["op": "create", "id": 33, "kind": "text", "props": ["text": "T"], "style": ["text_color": [0, 255, 0, 255]]],
            ["op": "children", "id": 21, "ids": [22]], ["op": "children", "id": 20, "ids": [21]],
            ["op": "children", "id": 32, "ids": [33]], ["op": "children", "id": 31, "ids": [32]],
            ["op": "children", "id": 30, "ids": [31]], ["op": "children", "id": 2, "ids": [20, 30]],
            ["op": "roots", "ids": [1, 2]],
        ]))
        let listRoute = RouteController(try XCTUnwrap(p.views[1]))
        let detailRoute = RouteController(try XCTUnwrap(p.views[2]))
        let listNav = p.navigationHost.makeNavigation(first: nil)
        let detailNav = p.navigationHost.makeNavigation(first: nil)
        let split = SplitIOS(list: listNav, detail: detailNav) { vcs, nav, animated in
            nav.setViewControllers(vcs, animated: animated)
            return true
        }
        p.navigationHost.split = split
        defer { p.navigationHost.split = nil }
        listNav.setViewControllers([listRoute], animated: false)
        detailNav.setViewControllers([detailRoute], animated: false)
        split.controller.setViewController(listNav, for: .primary)
        split.controller.setViewController(detailNav, for: .secondary)
        window.traitOverrides.horizontalSizeClass = .compact
        window.rootViewController = split.controller
        controller = split.controller
        split.controller.view.layoutIfNeeded()
        split.controller.show(.secondary)
        waitFor("the split collapses with detail nested in list") { split.controller.isCollapsed && split.nested }
        let topItem = try XCTUnwrap(p.navigationHost.barItems([HeaderShape.Item(try XCTUnwrap(p.views[20]))], detailRoute).first)
        detailRoute.navigationItem.rightBarButtonItems = [topItem]
        XCTAssertTrue(p.navigationHost.projectBottomToolbar(detailRoute, in: detailNav))
        p.navigationHost.showBottomToolbar(detailNav, for: detailRoute, animated: false)
        p.navigationHost.showBottomToolbar(listNav, for: detailRoute, animated: false)
        let bottomItem = try XCTUnwrap(detailRoute.bottomToolbar?.barItemsMade[31]?.bar)
        func check(_ item: UIBarButtonItem, expectedDimmed: Bool) throws {
            let image = UIImageView(image: try XCTUnwrap(item.image)); image.frame.size = CGSize(width: 36, height: 36)
            let current = expectedDimmed ? dimmed(red) : red
            assertColor(try pixel(image, x: 0.1), current, alpha: Double(current.cgColor.alpha) * 255)
        }
        try check(topItem, expectedDimmed: false)
        try check(bottomItem, expectedDimmed: false)
        try alert {
            XCTAssertEqual(listNav.navigationBar.tintAdjustmentMode, .dimmed)
            try check(topItem, expectedDimmed: true)
            try check(bottomItem, expectedDimmed: true)
        }
        try check(topItem, expectedDimmed: false)
        try check(bottomItem, expectedDimmed: false)
    }

    // A badge created for an arriving route (before joining a dimmed stack) draws dimmed on first
    // paint; one created before its route has any stack redraws dimmed when the route joins.
    func testBarBadgeMadeBeforeJoiningADimmedStackDrawsDimmed() throws {
        guard !UIApplication.shared.connectedScenes.isEmpty else { throw missing("scene", "an alert needs a scene window") }
        let p = mount()
        window.tintColor = red
        p.viewport.tintColor = red
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 20, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 21, "kind": "view", "style": ["background_color": tint]],
            ["op": "create", "id": 22, "kind": "text", "props": ["text": "A"], "style": ["text_color": [0, 255, 0, 255]]],
            ["op": "create", "id": 30, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 31, "kind": "view", "style": ["background_color": tint]],
            ["op": "create", "id": 32, "kind": "text", "props": ["text": "B"], "style": ["text_color": [0, 255, 0, 255]]],
            ["op": "children", "id": 21, "ids": [22]], ["op": "children", "id": 20, "ids": [21]], ["op": "children", "id": 2, "ids": [20]],
            ["op": "children", "id": 31, "ids": [32]], ["op": "children", "id": 30, "ids": [31]], ["op": "children", "id": 3, "ids": [30]],
            ["op": "roots", "ids": [1, 2, 3]],
        ]))
        let rootRoute = RouteController(try XCTUnwrap(p.views[1]))
        let arrivingRoute = RouteController(try XCTUnwrap(p.views[2]))
        let lateRoute = RouteController(try XCTUnwrap(p.views[3]))
        arrivingRoute.host = p.navigationHost
        lateRoute.host = p.navigationHost
        let nav = p.navigationHost.makeNavigation(first: nil)
        nav.setViewControllers([rootRoute], animated: false)
        window.rootViewController = nav
        controller = nav
        nav.view.layoutIfNeeded()
        func check(_ item: UIBarButtonItem, expectedDimmed: Bool) throws {
            let image = UIImageView(image: try XCTUnwrap(item.image)); image.frame.size = CGSize(width: 36, height: 36)
            let current = expectedDimmed ? dimmed(red) : red
            assertColor(try pixel(image, x: 0.1), current, alpha: Double(current.cgColor.alpha) * 255)
        }
        var arrivingItem: UIBarButtonItem!
        var lateItem: UIBarButtonItem!
        try alert {
            XCTAssertEqual(nav.navigationBar.tintAdjustmentMode, .dimmed)
            arrivingRoute.arriving = nav
            XCTAssertNil(arrivingRoute.navigationController)
            arrivingItem = try XCTUnwrap(p.navigationHost.barItems([HeaderShape.Item(try XCTUnwrap(p.views[20]))], arrivingRoute).first)
            try check(arrivingItem, expectedDimmed: true)

            XCTAssertNil(lateRoute.navigationController)
            XCTAssertNil(lateRoute.arriving)
            lateItem = try XCTUnwrap(p.navigationHost.barItems([HeaderShape.Item(try XCTUnwrap(p.views[30]))], lateRoute).first)
            try check(lateItem, expectedDimmed: false)
            nav.setViewControllers([rootRoute, arrivingRoute, lateRoute], animated: false)
            try check(lateItem, expectedDimmed: true)
        }
        try check(arrivingItem, expectedDimmed: false)
        try check(lateItem, expectedDimmed: false)
    }
}
#endif
