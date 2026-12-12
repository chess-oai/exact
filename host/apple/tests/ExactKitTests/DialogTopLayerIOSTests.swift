#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactDialogs

/// LLP 1035.001 D11 (#109): a `dialog` whose author painted its surface is
/// the author's box in HTML's top layer, not the platform's sheet or alert:
/// presented full screen over whatever is presented, a sheet included, with
/// no transition of UIKit's, laid out as written and centred in the window,
/// over UIKit's dimming; `closedby="any"` closes it on a tap outside its
/// box; a removal with an exit keeps it shown until the exit ends. A
/// `::backdrop` colour takes the place of the dimming, a sheet's too.
/// UIKit, so a simulator runs it: bun host/apple/build.mjs --test --ios
final class DialogTopLayerIOSTests: XCTestCase {
    /// A touch at a point of a view.
    private final class At: UITouch {
        let at: CGPoint, on: UIView
        init(_ at: CGPoint, on: UIView) { self.at = at; self.on = on; super.init() }
        override var view: UIView? { on }
        override func location(in view: UIView?) -> CGPoint { on.convert(at, to: view) }
    }
    private var window: UIWindow?
    private var kept: Presenter?
    private var session: ExactSession?

    override func tearDown() {
        if let p = kept, let controller = window?.rootViewController {
            spin { !p.menus.inTransition }
            p.menus.reset()
            spin { controller.presentedViewController == nil && !p.menus.inTransition }
        }
        session?.destroy()
        session = nil
        window?.isHidden = true
        window = nil
        kept = nil
        super.tearDown()
    }

    private func spin(_ seconds: TimeInterval = 3, until done: () -> Bool) {
        let end = Date().addingTimeInterval(seconds)
        while !done(), Date() < end { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
    }

    private func native(_ id: Int, _ props: [String: String], press: Bool, y: Double) -> [[String: Any]] {
        [["op": "create", "id": id, "kind": "control", "handlers": press ? ["press"] : [],
          "props": ["type": "button", "accessibilityRole": "button"].merging(props) { $1 }, "style": ["appearance": "auto"]],
         ["op": "frame", "id": id, "x": 20.0, "y": y, "w": 80.0, "h": 40.0]]
    }
    private static let painted: [String: Any] = ["background_color": [20, 23, 29, 255], "border_radius": 30.0, "written": ["background_color", "border_radius"]]

    /// A page (1) holding `form` (2), a bare dialog with a field, which is a
    /// sheet; `ask` (30), a painted dialog 300 by 180 of a text, Clear (32)
    /// and Cancel (33), the alert's shape; and `card` (40), painted, not of
    /// the alert's shape.
    /// The scene a presentation completes in, only in its window.
    private var scene: UIWindowScene? { UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first }
    private func page(_ scene: UIWindowScene, ask: [String: String] = [:]) -> (Presenter, UIViewController) {
        let p = Presenter(), controller = UIViewController()
        kept = p
        p.buttonFace = { id in var f = ButtonFace(); f.title = [32: "Clear", 33: "Cancel", 42: "Done"][id]; return f }
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        window.rootViewController = controller
        window.makeKeyAndVisible()
        p.viewport.frame = controller.view.bounds
        controller.view.addSubview(p.viewport)
        self.window = window
        let closes = ["commandfor": "ask", "command": "close"]
        var ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "props": ["id": "page"], "handlers": []],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "create", "id": 2, "kind": "view", "handlers": [], "props": ["id": "form", "semanticTag": "dialog"]],
            ["op": "frame", "id": 2, "x": 10.0, "y": 300.0, "w": 300.0, "h": 180.0],
            ["op": "create", "id": 3, "kind": "input", "props": ["id": "name"], "handlers": ["input"]],
            ["op": "frame", "id": 3, "x": 20.0, "y": 20.0, "w": 260.0, "h": 40.0],
            ["op": "create", "id": 30, "kind": "view", "handlers": [], "style": Self.painted,
             "props": ["id": "ask", "semanticTag": "dialog", "accessibilityRole": "alertdialog", "accessibilityLabel": "Clear history?"].merging(ask) { $1 }],
            ["op": "frame", "id": 30, "x": 0.0, "y": 500.0, "w": 300.0, "h": 180.0],
            ["op": "create", "id": 31, "kind": "text", "props": ["text": "Clear history?"], "handlers": []],
            ["op": "frame", "id": 31, "x": 20.0, "y": 20.0, "w": 260.0, "h": 20.0],
            ["op": "create", "id": 40, "kind": "view", "handlers": [], "style": Self.painted, "props": ["id": "card", "semanticTag": "dialog"]],
            ["op": "frame", "id": 40, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "create", "id": 41, "kind": "input", "props": ["id": "note"], "handlers": ["input"]],
            ["op": "frame", "id": 41, "x": 20.0, "y": 20.0, "w": 260.0, "h": 40.0],
        ]
        ops += native(32, closes, press: true, y: 60) + native(33, closes, press: false, y: 110)
        ops += native(42, ["commandfor": "card", "command": "close"], press: false, y: 80)
        ops += [["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 30, "ids": [31, 32, 33]], ["op": "children", "id": 40, "ids": [41, 42]],
                ["op": "children", "id": 1, "ids": [2, 30, 40]], ["op": "roots", "ids": [1]]]
        p.apply(wireBatch(ops))
        return (p, controller)
    }

    func testAPaintedDialogIsTheTopLayerOverAPresentedSheet() throws {
        guard let scene else { throw missing("scene", "a presentation completes only in a scene's window") }
        let (p, controller) = page(scene)
        p.dialogCommand("showModal", "form")
        spin { !p.menus.inTransition }
        let form = try XCTUnwrap(controller.presentedViewController as? DialogSheetController, "a bare dialog is a sheet")
        XCTAssertFalse(form.topLayer)
        XCTAssertEqual(form.modalPresentationStyle, .pageSheet)

        p.dialogCommand("showModal", "ask")
        spin { !p.menus.inTransition }
        let top = try XCTUnwrap(form.presentedViewController as? DialogSheetController, "presented over the sheet, not as an alert")
        XCTAssertTrue(top.topLayer)
        XCTAssertEqual(top.modalPresentationStyle, .overFullScreen)
        let ask = try XCTUnwrap(p.views[30])
        XCTAssertTrue(ask.superview === top.scroller, "its own subtree, laid out as written")
        XCTAssertEqual(ask.bounds.size, CGSize(width: 300, height: 180))
        top.view.layoutIfNeeded()
        XCTAssertEqual(ask.center.x, top.scroller.bounds.midX, accuracy: 0.5, "centred across the window")
        XCTAssertEqual(ask.center.y, top.scroller.bounds.midY, accuracy: 0.5, "and down it")
        XCTAssertEqual(top.backdrop.backgroundColor, DialogSheetController.dimming, "over UIKit's dimming")
        XCTAssertTrue(ask.accessibilityViewIsModal)
        XCTAssertEqual(p.dialogHost.observation?["presentation"] as? String, "top-layer")
        XCTAssertFalse(p.dialogHost.containingBlocks.contains { $0.0 == 30 }, "its block is the kernel's viewport, which the keys shrink (#3865)")

        p.dialogCommand("close", "ask")
        spin { form.presentedViewController == nil }
        XCTAssertNil(form.presentedViewController, "closed at once")
        XCTAssertTrue(controller.presentedViewController === form, "the sheet stays")
    }

    /// `closedby="any"` closes it on a tap outside its box, never inside it;
    /// without it a tap outside does nothing.
    func testATapOutsideItsBoxIsItsCloseRequestUnderClosedbyAny() throws {
        guard let scene else { throw missing("scene", "a presentation completes only in a scene's window") }
        for closedby in ["any", "closerequest"] {
            let (p, controller) = page(scene, ask: ["closedby": closedby])
            p.dialogCommand("showModal", "ask")
            spin { !p.menus.inTransition }
            let top = try XCTUnwrap(controller.presentedViewController as? DialogSheetController)
            top.view.layoutIfNeeded()
            let ask = try XCTUnwrap(p.views[30])
            let tap = UITapGestureRecognizer()
            XCTAssertEqual(top.gestureRecognizer(tap, shouldReceive: At(CGPoint(x: 5, y: 5), on: top.view)), closedby == "any", closedby)
            XCTAssertFalse(top.gestureRecognizer(tap, shouldReceive: At(ask.center, on: top.scroller)), "\(closedby): inside its box")
            tearDown()
        }
    }

    /// A painted dialog of any shape is the top layer, a field in it included.
    func testAPaintedFormIsTheTopLayerToo() throws {
        guard let scene else { throw missing("scene", "a presentation completes only in a scene's window") }
        let (p, controller) = page(scene)
        p.dialogCommand("showModal", "card")
        spin { !p.menus.inTransition }
        let top = try XCTUnwrap(controller.presentedViewController as? DialogSheetController)
        XCTAssertTrue(top.topLayer)
        XCTAssertTrue(p.views[40]?.superview === top.scroller)
    }

    /// The dialog fixture (`dialog-sheet-reads.contract`) booted in a scene's window.
    private func boot(_ scene: UIWindowScene) throws -> ExactSession {
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_DIALOG_SHEET_READS_PLAN"], "build.mjs --test --ios compiles the fixture's plan")
        let session = ExactApp.shared.makeSession(label: "dialog-top-layer")
        self.session = session
        let view = ExactView(session: session), host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        self.window = window
        XCTAssertNil(session.boot(plan: try Data(contentsOf: URL(fileURLWithPath: path)), size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        spin { session.state == .ready && session.presenter.root.window === window && !session.presenter.viewport.bounds.isEmpty }
        kept = session.presenter
        return session
    }

    func testPointReadsFollowTheNativeBackdropBelowAPopover() throws {
        guard let scene else { throw missing("scene", "a modal backdrop needs a scene's window") }
        let session = try boot(scene), p = session.presenter
        p.dialogCommand("showModal", "responsive")
        spin { !p.menus.inTransition }
        p.dialogCommand("showModal", "painted-point")
        spin { !p.menus.inTransition }
        let sheet = try XCTUnwrap(window?.rootViewController?.presentedViewController?.presentedViewController as? DialogSheetController)
        let dialog = try XCTUnwrap(p.views.values.first { $0.props["id"] == "painted-point" })
        let outside = CGPoint(x: 5, y: 5)
        func read(_ point: CGPoint, hit: String, hits: String, file: StaticString = #filePath, line: UInt = #line) {
            let at = p.viewportPoints(sheet.view.convert(CGRect(origin: point, size: .zero), to: p.viewport)).origin
            let sample = PointerSample(x: 0, y: 0, buttons: 0, pressure: 0, type: "mouse", id: 1, clientX: at.x, clientY: at.y)
            session.apply(session.runtime.pointer(dialog.id, .move, sample, now: session.now()))
            let state = session.runtime.agent("{\"op\":\"state\"}")
            let slots = ((try? JSONSerialization.jsonObject(with: Data(state.utf8))) as? [String: Any])?["slots"] as? [String: Any]
            XCTAssertEqual(slots?["hit"] as? String, hit, file: file, line: line)
            XCTAssertEqual(slots?["hits"] as? String, hits, file: file, line: line)
        }
        XCTAssertTrue(sheet.view.hitTest(outside, with: nil) === sheet.scroller)
        read(outside, hit: "painted-point", hits: "painted-point")
        // The dialog refuses its own hit, but its native backdrop still accepts it.
        let center = sheet.scroller.convert(CGPoint(x: dialog.bounds.midX, y: dialog.bounds.midY), from: dialog)
        XCTAssertTrue(sheet.scroller.hitTest(center, with: nil) === sheet.scroller)
        read(sheet.view.convert(center, from: sheet.scroller), hit: "painted-point", hits: "painted-point")
        p.menus.action("showPopover", ["point-pop"])
        let pop = try XCTUnwrap(p.views.values.first { $0.props["id"] == "point-pop" })
        let popAt = pop.convert(CGPoint(x: pop.bounds.midX, y: pop.bounds.midY), to: sheet.view)
        XCTAssertFalse(dialog.convert(dialog.bounds, to: sheet.view).contains(popAt), "the popover must be over the backdrop")
        let delivered = window?.hitTest(sheet.view.convert(popAt, to: window), with: nil)
        XCTAssertTrue(delivered === pop || delivered?.isDescendant(of: pop) == true, "\(String(describing: delivered))")
        read(popAt, hit: "point-pop", hits: "point-pop,painted-point")
        p.menus.drop(pop.id)
        spin { !p.menus.inTransition }
        sheet.view.isUserInteractionEnabled = false
        XCTAssertNil(sheet.view.hitTest(outside, with: nil))
        read(outside, hit: "none", hits: "")
        sheet.view.isUserInteractionEnabled = true
        let beyond = CGPoint(x: sheet.view.bounds.maxX + 1, y: 5)
        XCTAssertNil(sheet.view.hitTest(beyond, with: nil))
        read(beyond, hit: "none", hits: "")
    }

    /// A painted dialog taller than the window stops at the window (the
    /// modal dialog's `max-height`) and scrolls to what overflows it, a flat
    /// child and the Close button below it, as the sheet does.
    func testATallPaintedDialogScrollsToItsBottom() throws {
        guard let scene else { throw missing("scene", "a presentation completes only in a scene's window") }
        let p = try boot(scene).presenter
        p.dialogCommand("showModal", "painted-tall")
        spin { !p.menus.inTransition }
        let top = try XCTUnwrap(window?.rootViewController?.presentedViewController as? DialogSheetController)
        XCTAssertTrue(top.topLayer)
        top.view.layoutIfNeeded()
        let scroller = top.scroller
        let dialog = try XCTUnwrap(p.views.values.first { $0.props["id"] == "painted-tall" })
        let close = try XCTUnwrap(p.views.values.first { $0.props["id"] == "painted-tall-close" })
        XCTAssertLessThan(dialog.bounds.height, 2000, "capped at the window")
        let reach = dialog.convert(close.frame, to: scroller).maxY
        XCTAssertGreaterThan(reach, scroller.bounds.height, "its Close button is past the window")
        XCTAssertGreaterThanOrEqual(scroller.contentSize.height, reach - 0.5, "and within the scroll range")
        scroller.setContentOffset(CGPoint(x: 0, y: scroller.contentSize.height - scroller.bounds.height), animated: false)
        XCTAssertLessThanOrEqual(dialog.convert(close.frame, to: scroller).maxY, scroller.bounds.maxY + 0.5, "scrolled to, it shows")
        // `closedby="any"`: a tap on the control below the dialog's box is the
        // dialog's, never the backdrop's; one beside the dialog is.
        let tap = UITapGestureRecognizer()
        XCTAssertFalse(top.gestureRecognizer(tap, shouldReceive: At(CGPoint(x: close.bounds.midX, y: close.bounds.midY), on: close)), "the revealed Close is no backdrop")
        XCTAssertTrue(top.gestureRecognizer(tap, shouldReceive: At(CGPoint(x: scroller.bounds.maxX - 4, y: scroller.bounds.midY), on: scroller)), "beside the dialog is")
    }

    /// A child 100 points tall whose content shows 2,000 points past it
    /// (visible overflow) reaches the scroll range too, its Close included.
    func testADescendantsVisibleOverflowIsInTheScrollRange() throws {
        guard let scene else { throw missing("scene", "a presentation completes only in a scene's window") }
        let p = try boot(scene).presenter
        p.dialogCommand("showModal", "painted-deep")
        spin { !p.menus.inTransition }
        let top = try XCTUnwrap(window?.rootViewController?.presentedViewController as? DialogSheetController)
        top.view.layoutIfNeeded()
        let scroller = top.scroller
        let close = try XCTUnwrap(p.views.values.first { $0.props["id"] == "painted-deep-close" })
        let parent = try XCTUnwrap(close.superview as? NodeView)
        XCTAssertEqual(parent.bounds.height, 100, accuracy: 0.5, "a 100-point child")
        let reach = close.convert(close.bounds, to: scroller).maxY
        XCTAssertGreaterThan(reach, 2000, "its Close shows 2,000 points below it")
        XCTAssertGreaterThanOrEqual(scroller.contentSize.height, reach - 0.5, "within the scroll range")
    }

    /// The top layer resolves its presenter's theme, not the last one to
    /// apply, and a live edit retints it and leaves its dimming.
    func testTheTopLayerTakesItsPresentersThemeAndALiveEdit() throws {
        guard let scene else { throw missing("scene", "a presentation completes only in a scene's window") }
        let (p, controller) = page(scene)
        let other = Presenter()
        defer {
            _ = ThemeRoles.apply(wireBatch([["op": "roles", "roles": [String: Any]()]]).ops[0], root: p.root)
            _ = ThemeRoles.apply(wireBatch([["op": "roles", "roles": [String: Any]()]]).ops[0], root: other.root)
        }
        _ = ThemeRoles.apply(wireBatch([["op": "roles", "roles": ["AccentColor": [0, 200, 0, 255]]]]).ops[0], root: p.root)
        p.applyThemeTint()
        p.dialogCommand("showModal", "ask")
        spin { !p.menus.inTransition }
        let top = try XCTUnwrap(controller.presentedViewController as? DialogSheetController)
        // Another session's theme applies last.
        _ = ThemeRoles.apply(wireBatch([["op": "roles", "roles": ["AccentColor": [200, 0, 0, 255]]]]).ops[0], root: other.root)
        func rgb(_ c: UIColor?) throws -> [CGFloat] {
            var (r, g, b, a): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
            XCTAssertTrue(try XCTUnwrap(c).getRed(&r, green: &g, blue: &b, alpha: &a))
            return [r, g, b]
        }
        XCTAssertTrue(ThemeRoles.adopted(by: p.root).contains { $0 === top.view }, "its presenter adopted it")
        let ask = try XCTUnwrap(p.views[30])
        for (got, want) in zip(try rgb(ThemeRoles.color("AccentColor", in: ask)), [0, 200.0 / 255, 0]) { XCTAssertEqual(got, want, accuracy: 0.01, "its presenter's accent") }
        for (got, want) in zip(try rgb(top.view.tintColor), [0, 200.0 / 255, 0]) { XCTAssertEqual(got, want, accuracy: 0.01, "and tint") }
        _ = ThemeRoles.apply(wireBatch([["op": "roles", "roles": ["AccentColor": [0, 0, 200, 255]]]]).ops[0], root: p.root)
        p.applyThemeTint()
        for (got, want) in zip(try rgb(top.view.tintColor), [0, 0, 200.0 / 255]) { XCTAssertEqual(got, want, accuracy: 0.01, "a live edit retints it") }
        XCTAssertEqual(top.backdrop.backgroundColor, DialogSheetController.dimming, "and keeps its dimming")
    }

    /// A `::backdrop` colour is what lies beneath, in place of the dimming:
    /// the top layer's backdrop, and beneath a sheet, whose UIKit dimming
    /// goes; cleared, the dimming comes back (LLP 1035.001 D11).
    func testABackdropColourTakesThePlaceOfTheDimming() throws {
        guard let scene else { throw missing("scene", "a presentation completes only in a scene's window") }
        let (p, controller) = page(scene)
        let red: [String: Any] = ["backdrop_color": [255, 0, 0, 128], "written": ["backdrop_color"]]
        p.apply(wireBatch([["op": "style", "id": 2, "style": red]]))
        p.dialogCommand("showModal", "form")
        spin { !p.menus.inTransition }
        let form = try XCTUnwrap(controller.presentedViewController as? DialogSheetController)
        let sheet = try XCTUnwrap(form.sheetPresentationController)
        func rgba(_ c: UIColor?) -> [CGFloat] {
            var (r, g, b, a): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
            c?.getRed(&r, green: &g, blue: &b, alpha: &a)
            return [r, g, b, a].map { ($0 * 255).rounded() }
        }
        XCTAssertEqual(sheet.largestUndimmedDetentIdentifier, .init("exact.dialog"), "UIKit's dimming goes")
        XCTAssertTrue(form.backdrop.superview === form.presentationController?.containerView, "beneath the sheet")
        XCTAssertEqual(rgba(form.backdrop.backgroundColor), [255, 0, 0, 128])
        XCTAssertEqual(form.backdrop.alpha, 1, "faded in")
        p.apply(wireBatch([["op": "style", "id": 2, "style": [:]]]))
        XCTAssertNil(sheet.largestUndimmedDetentIdentifier, "cleared, UIKit's dimming is back")
        XCTAssertEqual(form.backdrop.backgroundColor, .clear)

        p.apply(wireBatch([["op": "style", "id": 30, "style": Self.painted.merging(["backdrop_color": [0, 0, 0, 0], "written": ["background_color", "border_radius", "backdrop_color"]]) { $1 }]]))
        p.dialogCommand("showModal", "ask")
        spin { !p.menus.inTransition }
        let top = try XCTUnwrap(form.presentedViewController as? DialogSheetController)
        XCTAssertEqual(rgba(top.backdrop.backgroundColor), [0, 0, 0, 0], "`transparent` lays nothing")
        XCTAssertNotNil(top.backdrop.backgroundColor)
    }

    /// A `::backdrop` filter blurs the whole window beneath the dim, beneath
    /// a sheet and in the top layer; it comes back after a cover, goes when
    /// cleared, and a top layer closed mid-fade fades out from where it was
    /// (LLP 1035.001 D11).
    func testABackdropFilterBlursBeneathTheDim() throws {
        guard let scene else { throw missing("scene", "a presentation completes only in a scene's window") }
        let (p, controller) = page(scene)
        let frost: [String: Any] = ["backdrop_part_filter": [["blur": 10]], "written": ["backdrop_part_filter"]]
        p.apply(wireBatch([["op": "style", "id": 2, "style": frost]]))
        p.dialogCommand("showModal", "form")
        spin { !p.menus.inTransition }
        let form = try XCTUnwrap(controller.presentedViewController as? DialogSheetController)
        let container = try XCTUnwrap(form.presentationController?.containerView)
        XCTAssertTrue(form.blur.effect is UIBlurEffect, "the sheet's window is blurred")
        XCTAssertEqual(form.blur.frame, container.bounds)
        XCTAssertTrue(container.subviews.first === form.blur, "beneath everything in the sheet's container, UIKit's dimming included")
        XCTAssertNil(form.sheetPresentationController?.largestUndimmedDetentIdentifier, "UIKit's dimming stays without a colour")
        // A cover over the sheet takes the backdrop away; it comes back after
        let cover = UIViewController()
        cover.modalPresentationStyle = .fullScreen
        form.present(cover, animated: false)
        spin { cover.viewIfLoaded?.window != nil }
        form.dismiss(animated: false)
        spin { cover.viewIfLoaded?.window == nil && form.backdrop.alpha == 1 }
        XCTAssertEqual(form.backdrop.alpha, 1, "back after a cover")
        XCTAssertTrue(form.blur.effect is UIBlurEffect)
        p.apply(wireBatch([["op": "style", "id": 2, "style": [:]]]))
        XCTAssertNil(form.blur.effect, "cleared, the blur goes")

        let top: [String: Any] = Self.painted.merging(["backdrop_part_filter": [["blur": 10]], "written": ["background_color", "border_radius", "backdrop_part_filter"]]) { $1 }
        p.apply(wireBatch([["op": "style", "id": 30, "style": top]]))
        p.dialogCommand("showModal", "ask")
        spin { !p.menus.inTransition }
        let layer = try XCTUnwrap(form.presentedViewController as? DialogSheetController)
        let window = try XCTUnwrap(layer.view.window)
        XCTAssertTrue(layer.blur.effect is UIBlurEffect, "the top layer's window is blurred")
        XCTAssertEqual(layer.blur.convert(layer.blur.bounds, to: window), window.bounds, "the whole window, the keys' region too")
        let views = layer.view.subviews
        XCTAssertLessThan(try XCTUnwrap(views.firstIndex(of: layer.blur)), try XCTUnwrap(views.firstIndex(of: layer.backdrop)), "beneath the dim")
        XCTAssertLessThan(try XCTUnwrap(views.firstIndex(of: layer.backdrop)), try XCTUnwrap(views.firstIndex(of: layer.scroller)), "and the dialog")
        // Closed with its dim 40% of the way in, the leaving fade starts
        // there, not from all the way in: read as soon as it is in the window
        layer.backdrop.layer.removeAllAnimations()
        layer.backdrop.alpha = 0.4
        CATransaction.flush()
        let leavingDim = { window.subviews.last { !($0 is UIVisualEffectView) && $0.backgroundColor == DialogSheetController.dimming } }
        var start: Float?, blurred = false
        p.dialogCommand("close", "ask")
        spin {
            if start == nil, let dim = leavingDim() {
                CATransaction.flush()
                start = dim.layer.presentation()?.opacity
                blurred = window.subviews.contains { $0 is UIVisualEffectView && $0 !== layer.blur }
            }
            return start != nil || layer.viewIfLoaded?.window == nil
        }
        let opacity = try XCTUnwrap(start, "the dim leaves in the window")
        XCTAssertLessThanOrEqual(opacity, 0.45, "from where its fade had reached")
        XCTAssertGreaterThan(opacity, 0.2)
        XCTAssertTrue(blurred, "and the blur with it")
        spin { leavingDim() == nil }
        XCTAssertNil(leavingDim(), "then both go")
    }

    /// Removed with an exit, it stays in the top layer until the exit ends,
    /// so its `-exact-exit-animation` is seen; then the presentation goes.
    func testAnExitPlaysInTheTopLayer() throws {
        guard let scene else { throw missing("scene", "a presentation completes only in a scene's window") }
        let (p, controller) = page(scene)
        p.dialogCommand("showModal", "ask")
        spin { !p.menus.inTransition }
        let top = try XCTUnwrap(controller.presentedViewController as? DialogSheetController)
        let ask = try XCTUnwrap(p.views[30])
        p.apply(wireBatch([["op": "exit", "id": 30], ["op": "children", "id": 1, "ids": [2, 40]]]))
        XCTAssertTrue(p.isLeaving(ask))
        XCTAssertTrue(ask.superview === top.scroller, "it plays its exit where it is shown")
        XCTAssertTrue(controller.presentedViewController === top)
        p.apply(wireBatch([["op": "destroy", "id": 30]]))
        spin { controller.presentedViewController == nil }
        XCTAssertNil(controller.presentedViewController, "the exit ended: the top layer goes")
        XCTAssertNil(ask.superview)
    }

    /// UIKit insets a native dialog sheet. D14's writer applies keyboard clearance to a top-layer dialog.
    func testNativeDialogSheetsUseUIKitInsetsAndTopLayerDialogsUseTheWriter() throws {
        guard let scene else { throw missing("scene", "a presentation completes only in a scene's window") }
        #if EXACT_INSPECT
        ScrollInsetsIOS.foreignWrites.removeAll()
        #endif
        let session = try boot(scene), p = session.presenter

        p.dialogCommand("showModal", "responsive")
        spin { !p.menus.inTransition }
        let sheet = try XCTUnwrap(window?.rootViewController?.presentedViewController as? DialogSheetController)
        XCTAssertFalse(sheet.topLayer)
        sheet.additionalSafeAreaInsets = UIEdgeInsets(top: 64, left: 24, bottom: 20, right: 0)
        sheet.view.setNeedsLayout()
        sheet.view.layoutIfNeeded()
        XCTAssertFalse(sheet.scroller.writtenWhole)
        XCTAssertEqual(sheet.scroller.contentInsetAdjustmentBehavior, .always)
        XCTAssertTrue(sheet.scroller.automaticallyAdjustsScrollIndicatorInsets)
        XCTAssertEqual(sheet.scroller.contentInset, .zero)
        XCTAssertGreaterThanOrEqual(sheet.scroller.adjustedContentInset.left, 24)
        XCTAssertEqual(sheet.scroller.adjustedContentInset, sheet.view.safeAreaInsets)
        XCTAssertEqual(sheet.scroller.verticalScrollIndicatorInsets, .zero)
        XCTAssertEqual(sheet.scroller.horizontalScrollIndicatorInsets, .zero)

        p.dialogCommand("showModal", "painted-point")
        spin { !p.menus.inTransition }
        let top = try XCTUnwrap(sheet.presentedViewController as? DialogSheetController)
        XCTAssertTrue(top.topLayer)
        top.view.layoutIfNeeded()
        XCTAssertTrue(top.scroller.writtenWhole, "top-layer scroller claimed by D14 writer")
        XCTAssertEqual(top.scroller.contentInsetAdjustmentBehavior, .never)
        XCTAssertTrue(top.scroller.automaticallyAdjustsScrollIndicatorInsets)
        XCTAssertEqual(top.scroller.contentInset, .zero)
        XCTAssertEqual(top.scroller.verticalScrollIndicatorInsets, .zero)
        XCTAssertEqual(top.scroller.horizontalScrollIndicatorInsets, .zero)

        let field = UITextField(frame: CGRect(x: 20, y: 20, width: 160, height: 36))
        top.view.addSubview(field)
        defer { field.removeFromSuperview() }
        XCTAssertTrue(field.becomeFirstResponder())
        spin { top.scroller.contentInset.bottom > 100 }
        let covered = top.scroller.contentInset.bottom
        XCTAssertGreaterThan(covered, 100, "top-layer keyboard overlap written via D14 writer")
        XCTAssertFalse(top.scroller.automaticallyAdjustsScrollIndicatorInsets)
        XCTAssertEqual(top.scroller.verticalScrollIndicatorInsets.bottom, covered, accuracy: 0.5)
        XCTAssertEqual(top.scroller.horizontalScrollIndicatorInsets.bottom, covered, accuracy: 0.5)
        field.resignFirstResponder()
        spin { top.scroller.contentInset.bottom < 0.5 }
        XCTAssertEqual(top.scroller.contentInset.bottom, 0, accuracy: 0.5)
        XCTAssertTrue(top.scroller.automaticallyAdjustsScrollIndicatorInsets)
        XCTAssertEqual(top.scroller.verticalScrollIndicatorInsets.bottom, 0, accuracy: 0.5)
        XCTAssertEqual(top.scroller.horizontalScrollIndicatorInsets.bottom, 0, accuracy: 0.5)

        // UIKit also owns the inset when the sheet has a large title and extra safe area
        p.dialogCommand("close", "painted-point")
        spin { sheet.presentedViewController == nil && !p.menus.inTransition }
        p.dialogCommand("close", "responsive")
        spin { window?.rootViewController?.presentedViewController == nil && !p.menus.inTransition }
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "view", "handlers": [],
             "props": ["id": "barred-large", "semanticTag": "dialog", "accessibilityRole": "dialog"]],
            ["op": "frame", "id": 60, "x": 0.0, "y": 0.0, "w": 360.0, "h": 900.0],
            ["op": "create", "id": 61, "kind": "view", "props": ["semanticTag": "header"], "handlers": []],
            ["op": "frame", "id": 61, "x": 0.0, "y": 0.0, "w": 360.0, "h": 44.0],
            ["op": "create", "id": 62, "kind": "text",
             "props": ["text": "Large Title", "accessibilityRole": "heading", "ariaLevel": "1"], "handlers": []],
            ["op": "frame", "id": 62, "x": 0.0, "y": 0.0, "w": 200.0, "h": 34.0],
            ["op": "children", "id": 61, "ids": [62]],
            ["op": "children", "id": 60, "ids": [61]],
            ["op": "children", "id": 1, "ids": [60]],
        ]))
        p.dialogCommand("showModal", "barred-large")
        spin { !p.menus.inTransition && window?.rootViewController?.presentedViewController != nil }
        let nav = try XCTUnwrap(window?.rootViewController?.presentedViewController as? UINavigationController)
        let barred = try XCTUnwrap(nav.topViewController as? DialogSheetController)
        barred.navigationItem.largeTitleDisplayMode = .always
        barred.additionalSafeAreaInsets = UIEdgeInsets(top: 30, left: 0, bottom: 0, right: 0)
        nav.view.setNeedsLayout()
        nav.view.layoutIfNeeded()
        barred.view.setNeedsLayout()
        barred.view.layoutIfNeeded()
        XCTAssertFalse(barred.scroller.writtenWhole)
        XCTAssertEqual(barred.scroller.contentInset, .zero)
        XCTAssertEqual(barred.scroller.adjustedContentInset.top, barred.view.safeAreaInsets.top, accuracy: 0.5)
        XCTAssertTrue(barred.scroller.automaticallyAdjustsScrollIndicatorInsets)
        XCTAssertEqual(barred.scroller.verticalScrollIndicatorInsets, .zero)
        #if EXACT_INSPECT
        XCTAssertEqual(ScrollInsetsIOS.foreignWrites, [], "D14's claim is respected")
        #endif
    }

    /// Top-layer modal dialog placement matches `exact-kernel`'s `modal_dialog_occupancy` and
    /// `top_layer_origin`: it honors `ExactView`'s offset within the window (no gap above the
    /// keyboard), respects `overlays-content` and `resizes-visual`, and respects
    /// `-exact-safe-area-ignore` opt-out for the keyboard bottom edge.
    func testTopLayerDialogPlacementMatchesKernelKeyboardPolicyAndViewportOffset() throws {
        guard let scene else { throw missing("scene", "a presentation and keyboard need a scene's window") }
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_DIALOG_SHEET_READS_PLAN"], "build.mjs --test --ios compiles the fixture's plan")
        let session = ExactApp.shared.makeSession(label: "dialog-top-layer-keyboard")
        self.session = session
        let view = ExactView(session: session), host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        window.rootViewController = host
        window.makeKeyAndVisible()
        let offsetFrame = CGRect(x: 0, y: 100, width: 402, height: 774)
        view.frame = offsetFrame
        host.view.addSubview(view)
        self.window = window
        XCTAssertNil(session.boot(plan: try Data(contentsOf: URL(fileURLWithPath: path)), size: offsetFrame.size).error)
        view.frame = offsetFrame
        view.layoutIfNeeded()
        spin { session.state == .ready && session.presenter.root.window === window && !session.presenter.viewport.bounds.isEmpty }
        let p = session.presenter
        kept = p

        // 1. Full-height top-layer dialog in an offset ExactView shrinks flush to the keyboard top.
        p.dialogCommand("showModal", "painted-full")
        spin { !p.menus.inTransition && host.presentedViewController is DialogSheetController }
        let fullTop = try XCTUnwrap(host.presentedViewController as? DialogSheetController)
        XCTAssertTrue(fullTop.topLayer)
        let fullDialog = try XCTUnwrap(p.views.values.first { $0.props["id"] == "painted-full" })
        let fullField = UITextField(frame: CGRect(x: 20, y: 20, width: 160, height: 36))
        fullTop.view.addSubview(fullField)
        XCTAssertTrue(fullField.becomeFirstResponder())
        spin(5) {
            guard let sample = KeyboardSampleIOS.existing(in: window)?.sample, sample.docked else { return false }
            let page = p.viewport.convert(p.viewport.pageBounds, to: fullTop.view)
            let kbTop = fullTop.view.convert(sample.frame, from: window).minY
            let expectedHeight = kbTop - page.minY
            return expectedHeight > 0 && abs(fullDialog.bounds.height - expectedHeight) < 1.5
        }
        fullTop.view.layoutIfNeeded()
        let fullSample = try XCTUnwrap(KeyboardSampleIOS.existing(in: window)?.sample)
        XCTAssertTrue(fullSample.docked)
        let fullPage = p.viewport.convert(p.viewport.pageBounds, to: fullTop.view)
        XCTAssertGreaterThanOrEqual(fullPage.minY, 99.5, "ExactView starts at y=100 in the window")
        let fullKbTop = fullTop.view.convert(fullSample.frame, from: window).minY
        XCTAssertEqual(fullDialog.frame.minY, fullPage.minY, accuracy: 1.0, "starts at the document viewport origin, not window y=0")
        XCTAssertEqual(fullDialog.frame.maxY, fullKbTop, accuracy: 1.0, "ends flush with the keyboard top with no gap")
        XCTAssertEqual(fullDialog.topLayerFrame(in: p.viewport).minY, 0, accuracy: 1.0, "document-space origin matches Kernel::top_layer_origin")
        fullField.resignFirstResponder()
        fullField.removeFromSuperview()
        p.dialogCommand("close", "painted-full")
        spin { host.presentedViewController == nil && !p.menus.inTransition }

        // 2. Centered top-layer dialog honors keyboardPolicy and -exact-safe-area-ignore opt-outs.
        p.dialogCommand("showModal", "painted-point")
        spin { !p.menus.inTransition && host.presentedViewController is DialogSheetController }
        let top = try XCTUnwrap(host.presentedViewController as? DialogSheetController)
        XCTAssertTrue(top.topLayer)
        let dialog = try XCTUnwrap(p.views.values.first { $0.props["id"] == "painted-point" })
        let root = try XCTUnwrap(p.root.subviews.first as? NodeView)
        let field = UITextField(frame: CGRect(x: 20, y: 20, width: 160, height: 36))
        top.view.addSubview(field)
        defer { field.removeFromSuperview() }
        XCTAssertTrue(field.becomeFirstResponder())
        spin(5) { KeyboardSampleIOS.existing(in: window)?.sample?.docked == true && top.scroller.contentInset.bottom > 100 }
        top.view.layoutIfNeeded()
        let sample = try XCTUnwrap(KeyboardSampleIOS.existing(in: window)?.sample)
        let page = p.viewport.convert(p.viewport.pageBounds, to: top.view)
        let kbTop = top.view.convert(sample.frame, from: window).minY
        let aboveKeysCenterY = page.minY + (kbTop - page.minY) / 2
        let fullViewportCenterY = page.midY
        XCTAssertGreaterThan(abs(fullViewportCenterY - aboveKeysCenterY), 50, "keyboard meaningfully shifts resizes-content center")

        // Default resizes-content: centered in [page.minY, kbTop].
        XCTAssertEqual(dialog.center.y, aboveKeysCenterY, accuracy: 1.0, "resizes-content centers above keyboard in document viewport space")
        XCTAssertGreaterThan(top.scroller.contentInset.bottom, 100)

        // 3. Scrolling the top-layer scroller must not shift dialog.center or inflate contentSize on refresh.
        let centerBeforeScroll = dialog.center
        let contentSizeBeforeScroll = top.scroller.contentSize
        top.scroller.contentOffset = CGPoint(x: 0, y: 80)
        p.dialogs.refreshFittedSheets()
        XCTAssertEqual(dialog.center.x, centerBeforeScroll.x, accuracy: 0.5, "refreshing a scrolled top-layer dialog keeps center.x stable")
        XCTAssertEqual(dialog.center.y, centerBeforeScroll.y, accuracy: 0.5, "refreshing a scrolled top-layer dialog keeps center.y stable")
        XCTAssertEqual(top.scroller.contentSize.width, contentSizeBeforeScroll.width, accuracy: 0.5, "refreshing a scrolled top-layer dialog keeps contentSize.width stable")
        XCTAssertEqual(top.scroller.contentSize.height, contentSizeBeforeScroll.height, accuracy: 0.5, "refreshing a scrolled top-layer dialog keeps contentSize.height stable")
        top.scroller.contentOffset = .zero

        // overlays-content: full viewport center and zero keyboard inset.
        p.apply(wireBatch([["op": "props", "id": Int(root.id), "set": ["interactiveWidget": "overlays-content"], "clear": []]]))
        XCTAssertEqual(dialog.center.y, fullViewportCenterY, accuracy: 1.0, "overlays-content centers in full viewport")
        XCTAssertEqual(top.scroller.contentInset.bottom, 0, accuracy: 0.5, "overlays-content adds no keyboard scroll inset")

        // resizes-visual: full viewport center (matching modal_dialog_occupancy == 0 / top_layer_origin).
        p.apply(wireBatch([["op": "props", "id": Int(root.id), "set": ["interactiveWidget": "resizes-visual"], "clear": []]]))
        XCTAssertEqual(dialog.center.y, fullViewportCenterY, accuracy: 1.0, "resizes-visual centers in full viewport")

        // Restore resizes-content, then opt out with -exact-safe-area-ignore="keyboard" (bit 1 = 2).
        p.apply(wireBatch([["op": "props", "id": Int(root.id), "set": ["interactiveWidget": "resizes-content"], "clear": []]]))
        XCTAssertEqual(dialog.center.y, aboveKeysCenterY, accuracy: 1.0)
        p.apply(wireBatch([["op": "style", "id": Int(dialog.id), "style": Self.painted.merging(["safe_area_ignore": 2]) { $1 }]]))
        XCTAssertEqual(dialog.center.y, fullViewportCenterY, accuracy: 1.0, "safe_area_ignore=keyboard centers in full viewport")
        XCTAssertEqual(top.scroller.contentInset.bottom, 0, accuracy: 0.5, "safe_area_ignore=keyboard adds no keyboard scroll inset")

        // -exact-safe-area-ignore="top" (bit 2 = 4) does not opt out of the bottom keyboard edge.
        p.apply(wireBatch([["op": "style", "id": Int(dialog.id), "style": Self.painted.merging(["safe_area_ignore": 4]) { $1 }]]))
        XCTAssertEqual(dialog.center.y, aboveKeysCenterY, accuracy: 1.0, "safe_area_ignore=top still clears keyboard bottom")

        // -exact-safe-area-ignore="bottom" (bit 4 = 16, no region named) opts out of both container and keyboard bottom.
        p.apply(wireBatch([["op": "style", "id": Int(dialog.id), "style": Self.painted.merging(["safe_area_ignore": 16]) { $1 }]]))
        XCTAssertEqual(dialog.center.y, fullViewportCenterY, accuracy: 1.0, "safe_area_ignore=bottom centers in full viewport")
        XCTAssertEqual(top.scroller.contentInset.bottom, 0, accuracy: 0.5)

        // 4. An embedded ExactView ending above the keyboard has 0 page occupancy but keeps scroller's keyboard inset.
        p.apply(wireBatch([["op": "style", "id": Int(dialog.id), "style": Self.painted.merging(["safe_area_ignore": 0]) { $1 }]]))
        view.frame = CGRect(x: 0, y: 100, width: 402, height: 300)
        view.layoutIfNeeded()
        p.dialogs.refreshFittedSheets()
        let shortPage = p.viewport.convert(p.viewport.pageBounds, to: top.view)
        XCTAssertLessThan(shortPage.maxY, kbTop - 20, "embedded ExactView ends above the keyboard")
        XCTAssertEqual(dialog.center.y, shortPage.midY, accuracy: 1.0, "zero page occupancy centers in embedded page")
        XCTAssertEqual(top.scroller.contentInset.bottom, top.view.bounds.maxY - kbTop, accuracy: 1.0, "full-screen scroller retains keyboard inset when embedded page ends above keys")
        view.frame = offsetFrame
        view.layoutIfNeeded()
        p.dialogs.refreshFittedSheets()

        // Clearing safe_area_ignore and dismissing keyboard returns to full viewport center with zero inset.
        XCTAssertEqual(dialog.center.y, aboveKeysCenterY, accuracy: 1.0)
        field.resignFirstResponder()
        spin(5) { KeyboardSampleIOS.existing(in: window)?.sample == nil && top.scroller.contentInset.bottom < 0.5 }
        XCTAssertEqual(dialog.center.y, fullViewportCenterY, accuracy: 1.0)
        XCTAssertEqual(top.scroller.contentInset.bottom, 0, accuracy: 0.5)
    }
}
#endif
