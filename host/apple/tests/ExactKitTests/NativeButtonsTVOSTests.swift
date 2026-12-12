// @ref LLP 1104 D6: the UIButton owns tvOS focus, including restoration and guides.
#if os(tvOS)
import UIKit
import XCTest
import ExactCore
@testable import ExactKit
@testable import ExactNavigation

final class NativeButtonsTVOSTests: XCTestCase {
    private final class FocusRootController: UIViewController {
        let content: UIView
        init(_ content: UIView) { self.content = content; super.init(nibName: nil, bundle: nil) }
        required init?(coder: NSCoder) { nil }
        override var preferredFocusEnvironments: [any UIFocusEnvironment] { [content] }
        override func viewDidLoad() {
            super.viewDidLoad()
            content.frame = view.bounds
            content.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            view.addSubview(content)
        }
    }

    private final class SelectPress: UIPress {
        override var type: UIPress.PressType { .select }
    }

    private func luminance(_ color: UIColor, style: UIUserInterfaceStyle) -> CGFloat {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        _ = color.resolvedColor(with: UITraitCollection(userInterfaceStyle: style)).getRed(&r, green: &g, blue: &b, alpha: &a)
        return 0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    func testNativeFocusOwnerRestoresReplacementAndDoesNotMakeAScrollerAStop() throws {
        let p = Presenter()
        var face = ButtonFace(); face.title = "Focus"
        p.buttonFace = { _ in face }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 800, height: 600))
        window.addSubview(p.viewport); window.makeKeyAndVisible()
        defer { window.isHidden = true }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["focusGuide": "auto"], "style": ["overflow_y": "scroll"]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 150],
            ["op": "content", "id": 1, "w": 300, "h": 600],
            ["op": "create", "id": 2, "kind": "control", "props": ["type": "button", "testId": "same"], "handlers": ["press"], "style": [:]],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 120, "h": 40],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]]]))
        let node = try XCTUnwrap(p.views[2]), control = try XCTUnwrap(p.controls.controls[2])
        XCTAssertFalse(node.canBecomeFocused); XCTAssertTrue(control.canBecomeFocused)
        p.focusKey = "same"
        XCTAssertTrue(p.focusReturn === control)
        XCTAssertTrue(try XCTUnwrap(p.views[1]?.scroll).holdsFocusableNode)
        XCTAssertFalse(try XCTUnwrap(p.views[1]).focusableScroller)
        p.focusGuides.sync(); p.focusGuides.focused(node); p.focusGuides.sync()
        let guide = try XCTUnwrap(p.views[1]?.layoutGuides.compactMap { $0 as? UIFocusGuide }.first)
        XCTAssertTrue(guide.preferredFocusEnvironments.first === control)
        p.apply(wireBatch([
            ["op": "create", "id": 3, "kind": "control", "props": ["type": "button", "testId": "same"], "handlers": ["press"], "style": [:]],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 120, "h": 40],
            ["op": "children", "id": 1, "ids": [3]], ["op": "destroy", "id": 2]]))
        XCTAssertTrue(p.focusReturn === p.controls.controls[3])
        XCTAssertTrue(guide.preferredFocusEnvironments.first === p.controls.controls[3], "the batch immediately retargets the guide to the replacement native owner")
    }

    /// Any two-argument `focus(id, preventScroll=…)` call (including explicit `false`)
    /// is refused by arity on tvOS before queuing or delivering focus (expo/exact#2782).
    func testFocusWithPreventScrollArgumentRefusesByArityOnTVOS() throws {
        let p = Presenter()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 800, height: 600))
        window.addSubview(p.viewport); window.makeKeyAndVisible()
        defer { window.isHidden = true }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 800, "h": 600],
            ["op": "create", "id": 2, "kind": "input", "props": ["id": "field", "value": ""]],
            ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 200, "h": 40],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
        ]))
        let fieldNode = try XCTUnwrap(p.views[2])
        let field = try XCTUnwrap(fieldNode.field)

        // Both explicit `false` and `true` are refused before delivering or queuing focus.
        p.focusElement(["field", false])
        XCTAssertNil(p.focusAsked)
        XCTAssertNil(p.pendingFocus)
        XCTAssertFalse(field.isFirstResponder)

        p.focusElement(["field", true])
        XCTAssertNil(p.focusAsked)
        XCTAssertNil(p.pendingFocus)
        XCTAssertFalse(field.isFirstResponder)

        // Even while unmounted, two-argument focus must not queue `pendingFocus`.
        p.viewport.removeFromSuperview()
        p.focusElement(["field", false])
        XCTAssertNil(p.focusAsked)
        XCTAssertNil(p.pendingFocus)

        // Ordinary one-argument `focus(id)` still reaches focus delivery.
        window.addSubview(p.viewport)
        p.focusElement(["field"])
        XCTAssertTrue(p.focusAsked === fieldNode)
    }

    /// #4039: tvOS platform backgrounds and system background/fill/gray roles
    /// follow light and dark interface styles so `.label` text remains legible.
    func testPlatformBackgroundAndSystemColorsFollowDarkAndLightAppearanceOnTVOS() throws {
        let darkLabel = luminance(.label, style: .dark)
        let lightLabel = luminance(.label, style: .light)
        XCTAssertGreaterThan(darkLabel, 0.9, "tvOS .label is light in dark mode")
        XCTAssertLessThan(lightLabel, 0.1, "tvOS .label is dark in light mode")

        let bg = UIColor.platformBackground(in: nil)
        XCTAssertLessThan(luminance(bg, style: .dark), 0.1, "default tvOS dark background contrasts with .label")
        XCTAssertGreaterThan(luminance(bg, style: .light), 0.9, "default tvOS light background contrasts with .label")

        for name in [
            "systemBackgroundColor", "secondarySystemBackgroundColor", "tertiarySystemBackgroundColor",
            "systemGroupedBackgroundColor", "secondarySystemGroupedBackgroundColor", "tertiarySystemGroupedBackgroundColor",
            "systemFillColor", "secondarySystemFillColor", "tertiarySystemFillColor", "quaternarySystemFillColor",
            "systemGray2Color", "systemGray3Color", "systemGray4Color", "systemGray5Color", "systemGray6Color",
            "lightTextColor", "darkTextColor",
        ] {
            let color = try XCTUnwrap(SystemColorNames.color(name), name)
            if name.contains("Background") {
                XCTAssertLessThan(luminance(color, style: .dark), 0.25, "\(name) dark")
                XCTAssertGreaterThan(luminance(color, style: .light), 0.9, "\(name) light")
            }
        }

        let session = ExactApp.shared.makeSession(label: "tvos-bg-appearance")
        defer { session.destroy() }
        let view = ExactView(session: session)
        let viewBg = try XCTUnwrap(view.backgroundColor)
        let viewportBg = try XCTUnwrap(session.presenter.viewport.backgroundColor)
        XCTAssertLessThan(luminance(viewBg, style: .dark), 0.1)
        XCTAssertGreaterThan(luminance(viewBg, style: .light), 0.9)
        XCTAssertLessThan(luminance(viewportBg, style: .dark), 0.1)
        XCTAssertGreaterThan(luminance(viewportBg, style: .light), 0.9)
    }

    /// #4040: empty `DocumentMount` stays hidden and pass-through overlays are
    /// transparent to tvOS focus occlusion, so initial focus lands on the first
    /// control, late-mounted controls gain focus, and Select activates them.
    func testInitialFocusNonOcclusionAndActivationOnTVOS() throws {
        let session = ExactApp.shared.makeSession(label: "tvos-focus-4040")
        defer { session.presenter.reset(); session.destroy() }
        let p = session.presenter
        var face1 = ButtonFace(); face1.title = "First"
        var face2 = ButtonFace(); face2.title = "Second"
        p.buttonFace = { $0 == 2 ? face1 : face2 }
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }

        let view = ExactView(session: session)
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 1920, height: 1080))
        let rootVC = FocusRootController(view)
        window.rootViewController = rootVC
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        XCTAssertTrue(p.documentMount.isHidden, "inactive DocumentMount must stay hidden so it never occludes viewport controls")

        // Mount an initially non-focusable loading view, then mount controls in a later batch.
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 1760, "h": 960],
            ["op": "roots", "ids": [1]],
        ]))
        view.layoutIfNeeded()
        waitForMainQueue()
        XCTAssertNil(UIFocusSystem.focusSystem(for: window)?.focusedItem)

        // Now mount two native buttons, one custom button, and a viewport-fixed banner.
        p.apply(wireBatch([
            ["op": "create", "id": 2, "kind": "control", "props": ["type": "button", "testId": "btn1"], "handlers": ["press"], "style": [:]],
            ["op": "frame", "id": 2, "x": 24, "y": 40, "w": 400, "h": 60],
            ["op": "create", "id": 3, "kind": "control", "props": ["type": "button", "testId": "btn2"], "handlers": ["press"], "style": [:]],
            ["op": "frame", "id": 3, "x": 24, "y": 120, "w": 400, "h": 60],
            ["op": "create", "id": 4, "kind": "button", "props": ["testId": "custom"], "handlers": ["press"], "style": ["appearance": "none"]],
            ["op": "frame", "id": 4, "x": 24, "y": 200, "w": 400, "h": 60],
            ["op": "create", "id": 5, "kind": "view", "props": ["fixedHost": "viewport:1"], "style": [:]],
            ["op": "frame", "id": 5, "x": 0, "y": 0, "w": 200, "h": 20],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5]],
        ]))
        rootVC.updateFocusIfNeeded()
        waitForMainQueue()

        let btn1 = try XCTUnwrap(p.controls.controls[2])
        let btn2 = try XCTUnwrap(p.controls.controls[3])
        let custom = try XCTUnwrap(p.views[4])

        XCTAssertTrue(p.fixedOverlay.viewportHolder.superview === view, "FixedHolder mounted over viewport")
        if #available(tvOS 18.0, *) {
            XCTAssertTrue(p.fixedOverlay.viewportHolder.isTransparentFocusItem)
            XCTAssertTrue(p.documentMount.isTransparentFocusItem)
        }
        XCTAssertFalse(String(describing: UIFocusDebugger.checkFocusability(for: btn2)).contains("occluded"))
        XCTAssertFalse(String(describing: UIFocusDebugger.checkFocusability(for: custom)).contains("occluded"))

        XCTAssertTrue(UIFocusSystem.focusSystem(for: window)?.focusedItem === btn1, "initial focus lands on first focusable control")
        XCTAssertTrue(p.focusedNode === p.views[2], "Presenter.focusedNode tracks tvOS focus")

        // Select activation works for both native and custom buttons.
        btn1.sendActions(for: .primaryActionTriggered)
        custom.pressesBegan([SelectPress()], with: nil)
        XCTAssertEqual(pressed, [2, 4])

        // Switching document host toggles DocumentMount visibility cleanly.
        p.hostDocument(fixed: true)
        XCTAssertFalse(p.documentMount.isHidden)
        p.hostDocument(fixed: false)
        XCTAssertTrue(p.documentMount.isHidden)
    }
}
#endif
