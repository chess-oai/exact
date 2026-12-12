#if os(iOS)
import UIKit
import ObjectiveC.runtime
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactMarkdown

/// LLP 1086.000.000 D2: the agent's `reveal` counts what a person sees as in
/// view, so a form's lower action under the software keyboard is scrolled
/// above it before a tap, as a finger would scroll the form, instead of
/// being left there for the tap to refuse.
final class RevealKeyboardIOSTests: XCTestCase {
    private func session(_ label: String, widget: String?, scroller: Bool) -> (ExactSession, UIWindow) {
        let session = ExactApp.shared.makeSession(label: label)
        let p = session.presenter
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        let window = UIWindow(frame: p.viewport.frame)
        window.addSubview(p.viewport)
        window.isHidden = false
        // The action (3, a view by its testId, with a child of its own) sits at
        // y 700–740: in the root page, or in a 2000-point scroller (2).
        var ops: [[String: Any]] = [["op": "create", "id": 1, "kind": "view"]]
        if let widget { ops.append(["op": "props", "id": 1, "set": ["interactiveWidget": widget]]) }
        ops += [
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "action"]],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "children", "id": 3, "ids": [4]],
        ]
        if scroller {
            ops += [
                ["op": "create", "id": 2, "kind": "view", "style": ["overflow_y": "scroll"]],
                ["op": "create", "id": 5, "kind": "view"],
                ["op": "children", "id": 5, "ids": [3]],
                ["op": "children", "id": 2, "ids": [5]],
                ["op": "children", "id": 1, "ids": [2]],
            ]
        } else {
            ops.append(["op": "children", "id": 1, "ids": [3]])
        }
        ops += [
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 3, "x": 16.0, "y": 700.0, "w": 368.0, "h": 40.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 368.0, "h": 40.0],
        ]
        if scroller {
            ops += [
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
                ["op": "content", "id": 2, "w": 400.0, "h": 2000.0],
                ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 400.0, "h": 2000.0],
            ]
        }
        p.apply(wireBatch(ops))
        return (session, window)
    }

    /// The action's middle, in the window.
    private func middle(_ session: ExactSession) throws -> CGFloat {
        let v = try XCTUnwrap(session.presenter.views[3])
        return v.convert(CGPoint(x: v.bounds.midX, y: v.bounds.midY), to: nil).y
    }

    /// A field the port shows whole does not move, however close it is to the port's end, as in a UIKit table; one
    /// the port covers moves by the least that shows it with eight points of air, on the device's pixel grid.
    func testARevealLeavesAShownFieldAndMovesACoveredOneOnThePixelGrid() throws {
        let (session, window) = session("reveal-one-pixel", widget: "overlays-content", scroller: true)
        defer { window.isHidden = true; session.destroy() }
        let p = session.presenter, scroll = try XCTUnwrap(p.views[2]?.scroll)
        scroll.traitOverrides.displayScale = 2
        scroll.updateTraitsIfNeeded()
        XCTAssertEqual(scroll.traitCollection.displayScale, 2)
        // The field ends at 740, and a port ending at 747.4 shows it whole
        scroll.contentInset.bottom = 52.6
        scroll.contentOffset = .zero
        let field = try XCTUnwrap(p.views[3])
        p.reveal(field, rect: field.bounds)
        XCTAssertEqual(scroll.contentOffset.y, 0, accuracy: 1e-6, "a field shown whole stays where it is")
        // A port ending at 739.4 covers 0.6 points of it: those and the air are 8.6 points, 8.5 on the 2x grid
        scroll.contentInset.bottom = 60.6
        p.reveal(field, rect: field.bounds)
        XCTAssertEqual(scroll.contentOffset.y, 8.5, accuracy: 1e-6, "a covered field moves by the least, with its air")
    }

    func testRevealScrollsAnActionUnderTheKeyboardAboveItUnderResizesVisual() throws {
        let (session, window) = session("reveal-keyboard-visual", widget: "resizes-visual", scroller: false)
        defer { window.isHidden = true; session.destroy() }
        let p = session.presenter
        // A keyboard whose top is 340 points above the window's bottom: the
        // web's `resizes-visual`, the opt-out, makes its overlap the viewport's inset.
        setKeyboard(p, top: 460)
        XCTAssertEqual(p.viewport.contentInset.bottom, 340)
        XCTAssertEqual(try middle(session), 720, accuracy: 0.5, "under the keyboard, inside the viewport's bounds")
        let reply = Agent(session: session).reveal(["id": 3])
        XCTAssertNil(reply["error"])
        XCTAssertEqual(reply["scrolled"] as? Bool, true, "\(reply)")
        XCTAssertLessThan(try middle(session), 460, "above the keyboard: \(reply)")
        // Already in view: nothing moves.
        let again = Agent(session: session).reveal(["id": 3])
        XCTAssertEqual(again["scrolled"] as? Bool, false, "\(again)")
    }

    func testRevealUsesTheKeyboardsTopUnderOverlaysContent() throws {
        let (session, window) = session("reveal-keyboard-overlays", widget: "overlays-content", scroller: true)
        defer { window.isHidden = true; session.destroy() }
        let p = session.presenter
        setKeyboard(p, top: 460)
        XCTAssertEqual(p.viewport.contentInset.bottom, 0, "overlays-content insets nothing")
        let reply = Agent(session: session).reveal(["id": 3])
        XCTAssertEqual(reply["scrolled"] as? Bool, true, "\(reply)")
        XCTAssertLessThan(try middle(session), 460, "above the keyboard: \(reply)")
    }

    /// A target wider than its horizontal scroller, its middle off the left:
    /// centring brings the middle in, where aligning its far edge (the
    /// right, past the port) would push it further out.
    func testRevealCentresATargetWiderThanItsScroller() throws {
        let session = ExactApp.shared.makeSession(label: "reveal-wide")
        let p = session.presenter
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        let window = UIWindow(frame: p.viewport.frame)
        window.addSubview(p.viewport)
        window.isHidden = false
        defer { window.isHidden = true; session.destroy() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_x": "scroll"]],
            ["op": "create", "id": 5, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "action"]],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 5, "ids": [3]],
            ["op": "children", "id": 2, "ids": [5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 100.0],
            ["op": "content", "id": 2, "w": 2000.0, "h": 100.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 2000.0, "h": 100.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 1500.0, "h": 100.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 1500.0, "h": 100.0],
        ]))
        let scroller = try XCTUnwrap(p.views[2]?.scroll)
        scroller.contentOffset.x = 1000
        let v = try XCTUnwrap(p.views[3])
        let reply = Agent(session: session).reveal(["id": 3])
        XCTAssertEqual(reply["scrolled"] as? Bool, true, "\(reply)")
        let middle = v.convert(CGPoint(x: v.bounds.midX, y: v.bounds.midY), to: nil).x
        XCTAssertTrue((0..<400).contains(middle), "its middle is in view: \(middle), \(reply)")
    }

    /// LLP 1116.003: in view is clear of a bar over the scroller, whether
    /// UIKit insets it or not: iOS 26's bars float over the content, and a
    /// scroller UIKit does not inset runs under them, its first rows hidden.
    func testThePortEndsAtABarOverTheScroller() throws {
        let session = ExactApp.shared.makeSession(label: "reveal-bar")
        defer { session.destroy() }
        let content = UIViewController()
        let nav = UINavigationController(rootViewController: content)
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.rootViewController = nav
        window.isHidden = false
        defer { window.isHidden = true }
        let sv = UIScrollView(frame: content.view.bounds)
        sv.contentInsetAdjustmentBehavior = .never
        sv.contentSize = CGSize(width: 402, height: 3000)
        content.view.addSubview(sv)
        nav.view.layoutIfNeeded()
        let bar = nav.navigationBar.convert(nav.navigationBar.bounds, to: sv)
        XCTAssertGreaterThan(bar.maxY, 0, "the bar is over the scroller")
        XCTAssertEqual(sv.adjustedContentInset.top, 0, "and UIKit does not inset it")
        let port = Agent(session: session).visiblePort(sv)
        XCTAssertGreaterThanOrEqual(port.minY, bar.maxY - 0.5, "the port starts under the bar: \(port), \(bar)")
        XCTAssertEqual(port.maxY, sv.bounds.maxY, accuracy: 0.5, "and ends at the scroller's end")
    }

    private func liveFixture(_ label: String, policy: String, plan: String = "EXACT_FIXTURE_PLAN") throws -> (ExactSession, ExactView, UIWindow, UITextField) {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let session = ExactApp.shared.makeSession(label: label)
        let view = ExactView(session: session)
        let host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.frame = window.screen.bounds
        window.rootViewController = host
        window.makeKeyAndVisible()
        view.frame = host.view.bounds
        view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        host.view.addSubview(view)
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment[plan])
        XCTAssertNil(session.boot(plan: try Data(contentsOf: URL(fileURLWithPath: path)), size: view.bounds.size).error)
        let p = session.presenter
        let root = try XCTUnwrap(p.root.subviews.first as? NodeView)
        p.apply(wireBatch([["op": "props", "id": Int(root.id), "set": ["interactiveWidget": policy]]]))
        view.fit()
        let field = UITextField(frame: CGRect(x: 20, y: 80, width: 180, height: 40))
        p.documentHost.addSubview(field)
        addTeardownBlock { window.endEditing(true); window.isHidden = true; session.destroy() }
        return (session, view, window, field)
    }

    private func until(_ description: String, _ ready: () -> Bool, file: StaticString = #filePath, line: UInt = #line) {
        let deadline = Date().addingTimeInterval(10)
        while !ready(), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        XCTAssertTrue(ready(), description, file: file, line: line)
    }

    func testKeyboardNotificationsDoNotBootAnUnmountedSession() {
        let session = ExactApp.shared.makeSession(label: "keyboard-unmounted-notification")
        defer { session.destroy() }
        let view = ExactView(session: session)
        view.bounds = CGRect(x: 0, y: 0, width: 400, height: 800)
        XCTAssertFalse(session.booted)
        NotificationCenter.default.post(name: UIResponder.keyboardWillChangeFrameNotification, object: nil,
                                        userInfo: [UIResponder.keyboardAnimationDurationUserInfoKey: 0.0])
        XCTAssertFalse(session.booted, "another session's keyboard must not boot this view")
        NotificationCenter.default.post(name: UIResponder.keyboardDidChangeFrameNotification, object: nil)
        XCTAssertFalse(session.booted, "settling the keyboard must not boot this view")
        XCTAssertFalse(view.hasKeyboardGuide, "an unmounted view needs no keyboard probe")
        let guides = view.layoutGuides.filter { $0 is UIKeyboardLayoutGuide }.count
        _ = Agent(session: session).stateSections()
        XCTAssertEqual(view.layoutGuides.filter { $0 is UIKeyboardLayoutGuide }.count, guides, "observing state does not create a keyboard guide")
    }

    func testKeyboardLayoutResolvesTheGuideAfterMovingItsContainer() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard guide layout needs the hosted app scene")
        }
        let (session, view, _, field) = try liveFixture("keyboard-layout-order", policy: "resizes-visual")
        let p = session.presenter
        field.keyboardType = .numberPad
        XCTAssertTrue(field.becomeFirstResponder())
        until("the keyboard occupies this session") { p.keyboardInset > 0 }
        let top = try XCTUnwrap(p.keyboardTop), overlap = p.keyboardInset
        var frame = view.frame
        frame.origin.y += 17
        frame.size.height -= 17
        view.frame = frame
        p.keyboardChanged(Notification(name: UIResponder.keyboardWillChangeFrameNotification,
                                       userInfo: [UIResponder.keyboardAnimationDurationUserInfoKey: 0.0]))
        let probe = try XCTUnwrap(view.inspectionOwned.first)
        XCTAssertEqual(view.frame, frame)
        XCTAssertEqual(try XCTUnwrap(p.keyboardTop), probe.convert(.zero, to: view.window).y, accuracy: 0.5,
                       "Exact agrees with the native guide constraint during a focus handoff")
        XCTAssertEqual(try XCTUnwrap(p.keyboardTop), top, accuracy: 0.5, "the keyboard stayed in the same window position")
        XCTAssertEqual(p.keyboardInset, overlap, accuracy: 0.5, "the container's bottom stayed in the same position")
    }

    func testLiveKeyboardBatchAndDismissalUseCurrentGeometryForEveryPolicy() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        for policy in ["resizes-content", "resizes-visual", "overlays-content"] {
            let (session, view, window, field) = try liveFixture("keyboard-batch-\(policy)", policy: policy)
            let p = session.presenter, full = p.viewport.frame
            XCTAssertTrue(field.becomeFirstResponder())
            until("the real keyboard occupies this session") { p.hasKeyboardEditor && p.keyboardInset > 0 }
            let occupied = try XCTUnwrap(p.keyboardTop)
            // Notification payloads cannot replace guide geometry, including a stale hide
            p.keyboardChanged(Notification(name: UIResponder.keyboardWillChangeFrameNotification, userInfo: [
                UIResponder.keyboardFrameEndUserInfoKey: CGRect(x: 0, y: window.bounds.maxY, width: window.bounds.width, height: 300),
                UIResponder.keyboardAnimationDurationUserInfoKey: 0.0,
            ]))
            XCTAssertEqual(p.keyboardTop, occupied)
            let hidden = expectation(forNotification: UIResponder.keyboardDidHideNotification, object: nil)
            p.onCommand = { _, _, _ in
                XCTAssertTrue(p.applying)
                p.keyboardChanged(Notification(name: UIResponder.keyboardWillChangeFrameNotification, userInfo: [
                    UIResponder.keyboardFrameEndUserInfoKey: window.bounds,
                    UIResponder.keyboardAnimationDurationUserInfoKey: 0.0,
                ]))
                field.resignFirstResponder()
            }
            p.apply(wireBatch([["op": "command", "name": "keyboard-batch", "args": []]]))
            p.onCommand = nil
            XCTAssertFalse(p.hasKeyboardEditor)
            XCTAssertNil(p.keyboardTop, "a queued resize rereads ownership after its editor resigns")
            XCTAssertEqual(p.keyboardInset, 0)
            XCTAssertEqual(p.viewport.contentInset.bottom, 0)
            XCTAssertEqual(p.viewport.verticalScrollIndicatorInsets.bottom, 0)
            wait(for: [hidden], timeout: 10)
            XCTAssertEqual(view.keyboardGuideFrame.height, 0)
            XCTAssertEqual(p.viewport.frame, full)
            window.isHidden = true
            session.destroy()
        }
    }

    func testTextAndPasswordHandoffsFollowTheKeyboardLayoutGuide() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "focus handoffs need the hosted app keyboard and layout cycle")
        }
        let (session, view, window, field) = try liveFixture("keyboard-live-guide", policy: "resizes-content", plan: "EXACT_HEADLESS_PLAN")
        let p = session.presenter
        field.textContentType = .username
        let password = UITextField(frame: CGRect(x: 20, y: 140, width: 180, height: 40))
        password.isSecureTextEntry = true
        password.textContentType = .password
        p.viewport.addSubview(password)
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        XCTAssertTrue(field.becomeFirstResponder())
        wait(for: [shown], timeout: 10)

        var frames = 0, compared = 0
        var largestGap: CGFloat = 0
        let sampler = KeyboardGuideSampler {
            frames += 1
            guard p.hasKeyboardEditor, let top = p.keyboardTop else { return }
            let guide = view.keyboardGuideFrame
            guard guide.height > 0 else { return }
            compared += 1
            let live = view.convert(CGPoint(x: 0, y: guide.minY), to: window).y
            largestGap = max(largestGap, abs(top - live))
        }
        let display = CADisplayLink(target: sampler, selector: #selector(KeyboardGuideSampler.sample))
        display.add(to: .main, forMode: .common)
        defer { display.invalidate() }
        for target in [password, field, password] {
            let before = frames
            XCTAssertTrue(target.becomeFirstResponder())
            until("display frames observe the focus handoff") { frames >= before + 12 }
        }
        XCTAssertGreaterThan(compared, 0, "display frames compare the editing session with its live guide")
        XCTAssertEqual(largestGap, 0, accuracy: 0.5, "the session follows UIKit's guide through native keyboard height changes")
        let hidden = expectation(forNotification: UIResponder.keyboardDidHideNotification, object: nil)
        XCTAssertTrue(password.resignFirstResponder())
        wait(for: [hidden], timeout: 10)
        XCTAssertEqual(p.keyboardInset, 0)
    }

    /// Each policy draws its own keyboard inset on an ordinary page's viewport, and a change of policy while editing
    /// leaves none of the previous one's (LLP 1123 D7): `resizes-visual` takes the overlap as the viewport's keyboard
    /// term, content and indicators alike, and the other policies draw none.
    func testChangingPolicyWhileEditingClearsThePreviousViewportInset() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard policy changes need the hosted app responder lifecycle")
        }
        let (session, _, _, field) = try liveFixture("keyboard-policy-change", policy: "resizes-visual", plan: "EXACT_HEADLESS_PLAN")
        let p = session.presenter
        XCTAssertFalse(p.navigationHost.wantsWholeView, "this page has no native navigation")
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        XCTAssertTrue(field.becomeFirstResponder())
        wait(for: [shown], timeout: 10)
        until("the visual policy insets the ordinary page") { p.keyboardInset > 0 && p.viewport.contentInset.bottom > 0 }
        let root = try XCTUnwrap(p.root.subviews.first as? NodeView)
        for policy in ["resizes-content", "overlays-content", "resizes-visual", "resizes-content"] {
            p.apply(wireBatch([["op": "props", "id": Int(root.id), "set": ["interactiveWidget": policy]]]))
            until("\(policy) removes the previous policy's inset") {
                let range = policy == "resizes-visual" ? p.keyboardInset : 0
                return p.keyboardInset > 0 && abs(p.viewport.contentInset.bottom - range) < 0.5
                    && abs(p.viewport.verticalScrollIndicatorInsets.bottom - range) < 0.5
            }
        }
        let hidden = expectation(forNotification: UIResponder.keyboardDidHideNotification, object: nil)
        field.resignFirstResponder()
        wait(for: [hidden], timeout: 10)
        until("dismissal leaves no inset from the earlier policy") { p.keyboardInset == 0 }
        XCTAssertEqual(p.viewport.contentInset.bottom, 0)
        XCTAssertEqual(p.viewport.verticalScrollIndicatorInsets.bottom, 0)
    }

    func testLiveKeyboardHandoffAndRemountDoNotLeaveTheOtherSessionInset() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let (a, av, window, af) = try liveFixture("keyboard-owner-a", policy: "resizes-visual")
        let host = try XCTUnwrap(window.rootViewController)
        let aRoot = try XCTUnwrap(a.presenter.root.subviews.first as? NodeView)
        a.presenter.apply(wireBatch([["op": "props", "id": Int(aRoot.id), "set": ["viewportFit": "cover"]]]))
        av.fit()
        let b = ExactApp.shared.makeSession(label: "keyboard-owner-b"), bv = ExactView(session: b)
        bv.frame = av.frame
        host.view.addSubview(bv)
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_FIXTURE_PLAN"])
        XCTAssertNil(b.boot(plan: try Data(contentsOf: URL(fileURLWithPath: path)), size: bv.bounds.size).error)
        let root = try XCTUnwrap(b.presenter.root.subviews.first as? NodeView)
        b.presenter.apply(wireBatch([["op": "props", "id": Int(root.id), "set": ["interactiveWidget": "resizes-visual"]]]))
        bv.fit()
        let bf = UITextField(frame: af.frame)
        b.presenter.viewport.addSubview(bf)
        defer { bf.resignFirstResponder(); b.destroy() }
        XCTAssertTrue(af.becomeFirstResponder())
        until("only A avoids A's keyboard") { a.presenter.keyboardInset > 0 && b.presenter.keyboardInset == 0 }
        XCTAssertGreaterThan(bv.keyboardLayoutGuide.layoutFrame.height, 0, "geometry alone cannot establish ownership")
        XCTAssertTrue(bf.becomeFirstResponder())
        until("only B avoids B's keyboard") { a.presenter.keyboardInset == 0 && b.presenter.keyboardInset > 0 }
        XCTAssertNil(a.presenter.keyboardTop)
        XCTAssertTrue(af.becomeFirstResponder())
        until("ownership returns to A") { a.presenter.keyboardInset > 0 && b.presenter.keyboardInset == 0 }
        let lastSize = a.presenter.viewportSize, lastInsets = a.presenter.insets, lastScreen = a.screenSize
        av.removeFromSuperview()
        XCTAssertNil(a.presenter.keyboardTop)
        XCTAssertEqual(a.presenter.keyboardInset, 0)
        XCTAssertEqual(a.presenter.viewportSize, lastSize, "unmounting preserves the last document layout")
        XCTAssertEqual(a.presenter.insets, lastInsets, "an absent window cannot replace the last safe area")
        XCTAssertEqual(a.screenSize, lastScreen)
        af.resignFirstResponder()
        host.view.addSubview(av)
        av.fit()
        XCTAssertNil(a.presenter.keyboardTop)
        XCTAssertEqual(a.presenter.keyboardInset, 0)
        XCTAssertTrue(af.becomeFirstResponder())
        until("a remounted session observes the keyboard") { a.presenter.keyboardInset > 0 }
        af.resignFirstResponder()
        until("the remounted session releases its inset") { a.presenter.keyboardInset == 0 }
    }

    func testMarkdownLinkPromptKeepsLiveSessionOwnership() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let (session, _, window, _) = try liveFixture("keyboard-markdown-prompt", policy: "resizes-visual")
        let p = session.presenter
        ExactMarkdown.install()
        p.apply(wireBatch([
            ["op": "create", "id": 4000001, "kind": "textarea", "props": ["markup": "markdown", "value": "A link"]],
            ["op": "frame", "id": 4000001, "x": 20.0, "y": 100.0, "w": 200.0, "h": 100.0],
        ]))
        let node = try XCTUnwrap(p.views[4000001])
        p.viewport.addSubview(node)
        let editor = try XCTUnwrap(node.textArea)
        XCTAssertTrue(editor.becomeFirstResponder())
        until("the Markdown editor has a keyboard") { p.keyboardInset > 0 }
        node.markdownEditLink()
        let host = try XCTUnwrap(window.rootViewController)
        until("the native link prompt is editing") {
            (host.presentedViewController as? UIAlertController)?.textFields?.first?.isFirstResponder == true
        }
        XCTAssertFalse(p.mounts(try XCTUnwrap(p.keyboardPrompt)), "the prompt is outside this session's view mounts")
        XCTAssertTrue(p.hasKeyboardEditor)
        until("the prompt's keyboard geometry arrives") { p.keyboardInset > 0 }
        XCTAssertGreaterThan(p.keyboardInset, 0)
        host.dismiss(animated: true)
        until("the prompt is dismissed") { host.presentedViewController == nil }
        window.endEditing(true)
        until("dismissing the prompt releases keyboard ownership") { !p.hasKeyboardEditor && p.keyboardInset == 0 }
        XCTAssertNil(p.keyboardTop)
    }

    private func spin(_ seconds: Double) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }

    /// LLP 1116 D2: keyboard avoidance is the default, as in a hand-built
    /// app. A root that names no `interactive-widget` ends the viewport at
    /// the keyboard's top, so the routes end above the keys, a scroller's
    /// last rows and the field in it reachable there; `resizes-visual` opts
    /// out to an inset on the route's scrollport.
    func testTheDefaultEndsTheViewportAtTheKeyboardsTop() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard ownership requires the hosted app responder chain")
        }
        let env = ProcessInfo.processInfo.environment
        let plan = try Data(contentsOf: URL(fileURLWithPath: try XCTUnwrap(env["EXACT_FIXTURE_PLAN"], "build.mjs --test --ios compiles the fixture's plan")))
        let session = ExactApp.shared.makeSession(label: "keyboard-default")
        let view = ExactView(session: session)
        let host = UIViewController()
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        defer { session.destroy(); window.isHidden = true }
        XCTAssertNil(session.boot(plan: plan, size: CGSize(width: 402, height: 874)).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        spin(0.3)
        let p = session.presenter
        XCTAssertNil(p.interactiveWidget, "the fixture's root names none")
        XCTAssertEqual(p.keyboardPolicy, "resizes-content")
        XCTAssertEqual((Agent(session: session).stateSections()["keyboard"] as? [String: Any])?["policy"] as? String, "resizes-content", "the agent reports it")
        let route = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "route-home" })
        // Measure `laidOutBox`: the route's covering frame may extend through the keyboard layer for a reaching vertical scroller (LLP 1123 D13)
        let bottom = { route.convert(route.laidOutBox, to: nil).maxY }
        // The home tab ends above a bottom tab bar. On a Duo the bar can stand beside it instead.
        let controller = try XCTUnwrap(p.navigationHost.controllers[route.id])
        let surface = try XCTUnwrap(controller.viewIfLoaded)
        let safeBottom = surface.convert(surface.safeAreaLayoutGuide.layoutFrame, to: nil).maxY
        XCTAssertEqual(bottom(), safeBottom, accuracy: 0.5, "the whole safe area of the route without a keyboard")
        setKeyboard(p, top: 574)
        spin(0.3)
        XCTAssertEqual(p.viewportSize, window.bounds.size, "native navigation keeps the application root full-size")
        XCTAssertEqual(p.viewport.frame, window.bounds, "the native container keeps the whole window")
        XCTAssertEqual(p.viewport.contentInset.bottom, 0, "nothing to pan")
        XCTAssertEqual(p.keyboardInset, 300, accuracy: 0.5, "the overlap, against the viewport without it")
        XCTAssertEqual(bottom(), 574, accuracy: 0.5, "the route ends above the keys")
        setKeyboard(p, top: nil)
        XCTAssertNil(p.keyboardTop)
        XCTAssertEqual(p.keyboardInset, 0)
        spin(0.3)
        XCTAssertEqual(bottom(), safeBottom, accuracy: 0.5)
        // The opt-out: the web's inset, the layout viewport left alone.
        let root = try XCTUnwrap(p.root.subviews.first as? NodeView)
        p.apply(wireBatch([["op": "props", "id": Int(root.id), "set": ["interactiveWidget": "resizes-visual"]]]))
        XCTAssertEqual(p.keyboardPolicy, "resizes-visual")
        setKeyboard(p, top: 574)
        spin(0.3)
        let scrollport = try XCTUnwrap(controller.contentViewport)
        XCTAssertEqual(scrollport.contentInset.bottom, 300, accuracy: 0.5, "the route's scrollport takes the overlap")
        XCTAssertEqual(p.viewport.contentInset.bottom, 0, "the outer page gains no keyboard range")
        XCTAssertEqual(bottom(), safeBottom, accuracy: 0.5, "laid out as without a keyboard")
        setKeyboard(p, top: nil)
        for policy in ["resizes-content", "overlays-content"] {
            p.apply(wireBatch([["op": "props", "id": Int(root.id), "set": ["interactiveWidget": policy]]]))
            setKeyboard(p, top: 574)
            p.hostDocument(fixed: false)
            XCTAssertEqual(p.viewport.contentInset.bottom, 0, "\(policy) adds no scroll range when native ownership ends")
            p.navigationHost.fitOwner()
            XCTAssertEqual(p.viewport.contentInset.bottom, 0, "\(policy) adds no scroll range when ownership returns")
            setKeyboard(p, top: nil)
        }
    }



    func testWithoutAKeyboardAnActionInsideTheViewportStaysPut() throws {
        let (session, window) = session("reveal-keyboard-none", widget: nil, scroller: true)
        defer { window.isHidden = true; session.destroy() }
        let reply = Agent(session: session).reveal(["id": 3])
        XCTAssertEqual(reply["scrolled"] as? Bool, false, "\(reply)")
        XCTAssertEqual(try middle(session), 720, accuracy: 0.5)
    }

    func testKeyboardRevealLeavesAnInteractiveDragAlone() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "keyboard reveal needs a mounted native editor") }
        let (session, window) = session("keyboard-drag-reveal", widget: "resizes-visual", scroller: true)
        defer { window.endEditing(true); window.isHidden = true; session.destroy() }
        let p = session.presenter, node = try XCTUnwrap(p.views[3]), owner = try XCTUnwrap(p.views[2])
        window.isHidden = true
        window.windowScene = scene
        let host = UIViewController()
        window.rootViewController = host
        host.view.addSubview(p.viewport)
        let scroll = KeyboardDragScroll(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        scroll.contentInsetAdjustmentBehavior = .never
        scroll.contentSize = CGSize(width: 400, height: 2000)
        p.viewport.addSubview(scroll)
        scroll.addSubview(node)
        owner.scroll = scroll
        // The window follows the pans under way on its scroll views
        KeyboardSampleIOS.install(in: window)
        let drag = KeyboardDrag.bind(scroll, to: owner)
        let field = UITextField(frame: node.bounds)
        node.addSubview(field)
        window.makeKeyAndVisible()
        XCTAssertTrue(field.becomeFirstResponder())
        setKeyboard(p, top: 460)
        // What the real keyboard's arrival reveals happens first, so that later only the drag's end reveals
        let until = Date().addingTimeInterval(2)
        while Date() < until { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        for dismissal in [UIScrollView.KeyboardDismissMode.interactive, .interactiveWithAccessory] {
            scroll.keyboardDismissMode = dismissal
            drag.track(.began)
            scroll.contentOffset = .zero
            p.revealEditorAsTheKeysMove()
            p.revealSettledEditor()
            XCTAssertEqual(scroll.contentOffset, .zero, "mode \(dismissal.rawValue): the finger owns the offset")
        }
        drag.track(.ended)
        XCTAssertEqual(scroll.contentOffset, .zero, "the reveal the drag held waits for the main queue's next turn")
        waitFor("the reveal the drag held runs as it ends", cap: 5) { scroll.contentOffset.y > 0 }
        // A touch that rests and lifts without a pan is no drag, as UIKit's keys follow only a pan: the reveal runs
        scroll.contentOffset = .zero
        scroll.simulatedTracking = true
        p.revealEditorAsTheKeysMove()
        XCTAssertGreaterThan(scroll.contentOffset.y, 0, "a touch that never pans holds no reveal")
        scroll.simulatedTracking = false
        drag.track(.began)
        scroll.contentOffset = .zero
        scroll.keyboardDismissMode = .onDrag
        p.revealEditorAsTheKeysMove()
        XCTAssertGreaterThan(scroll.contentOffset.y, 0, "a scroller that dismisses the keyboard on drag does not stop the reveal")
        // A commit that takes the interactive mode from under a resting finger runs the reveal the drag held after its
        // batch, with no move or lift of the finger
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["keyboardDismissMode": "interactive"], "clear": []]]))
        XCTAssertEqual(scroll.keyboardDismissMode, .interactive, "the node's mode reaches the scroller bound to it")
        scroll.contentOffset = .zero
        p.revealEditorAsTheKeysMove()
        XCTAssertEqual(scroll.contentOffset, .zero, "the finger owns the offset again")
        p.apply(wireBatch([["op": "props", "id": 2, "set": [:], "clear": ["keyboardDismissMode"]]]))
        XCTAssertEqual(scroll.keyboardDismissMode, UIScrollView.KeyboardDismissMode.none, "cleared: UIKit's")
        XCTAssertEqual(scroll.contentOffset, .zero, "the reveal the drag held waits for the main queue's next turn")
        waitFor("the held reveal runs after the batch that cleared the mode", cap: 5) { scroll.contentOffset.y > 0 }
        // A mode cleared and restored before the main queue's next turn: the reveal waits for the pan's end, and runs then
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["keyboardDismissMode": "interactive"], "clear": []]]))
        scroll.contentOffset = .zero
        p.revealEditorAsTheKeysMove()
        p.apply(wireBatch([["op": "props", "id": 2, "set": [:], "clear": ["keyboardDismissMode"]]]))
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["keyboardDismissMode": "interactive"], "clear": []]]))
        waitForMainQueue("the reveal queued as the mode was cleared has had its turn")
        XCTAssertEqual(scroll.contentOffset, .zero, "the finger owns the offset while the restored mode follows it")
        XCTAssertTrue(p.revealOwed, "the reveal still waits")
        drag.track(.ended)
        waitFor("the reveal runs as the pan ends", cap: 5) { scroll.contentOffset.y > 0 && !p.revealOwed }
    }

    func testAHostedNativeEditorIsRevealedWhenTheKeyboardMoves() throws {
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else { throw missing("scene", "UIKit's responder search needs the native editor in an app scene") }
        let (session, window) = session("native-editor-reveal", widget: "resizes-visual", scroller: true)
        defer { window.endEditing(true); window.isHidden = true; session.destroy() }
        let p = session.presenter, node = try XCTUnwrap(p.views[3])
        window.isHidden = true
        window.windowScene = scene
        let host = UIViewController()
        window.rootViewController = host
        host.view.addSubview(p.viewport)
        let field = UITextField(frame: CGRect(x: 0, y: 0, width: 180, height: 40))
        node.addSubview(field)
        window.makeKeyAndVisible()
        XCTAssertTrue(field.becomeFirstResponder())
        XCTAssertTrue(p.hasKeyboardEditor)
        setKeyboard(p, top: 460)
        XCTAssertTrue(p.editor === node)
        XCTAssertLessThanOrEqual(field.convert(field.bounds, to: window).maxY, 460)
    }

    /// #3514: when a vertical scroll's focused field has trailing chrome overflowing the scrollport
    /// while its editing area already fits horizontally, bottom-keyboard avoidance reveals vertically
    /// without shifting `contentOffset.x`; a field whose editing area sits off-port still shifts x.
    func testBottomKeyboardAvoidanceKeepsHorizontalOffsetWhenFieldEditingAreaFits() throws {
        let p = Presenter()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 600))
        window.addSubview(p.viewport)
        p.viewport.frame = window.bounds
        window.isHidden = false
        defer { window.isHidden = true; p.reset() }

        // Border box of field 3 is x=16..398 (8pt trailing chrome past 390pt scrollport), creating
        // horizontal range (contentSize.width = 398), while editing area is x=28..386 (fits in 0..390).
        // Field 4 sits off-port horizontally (x=420..620) as the positive control.
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "scroll", "style": ["overflow_x": "auto", "overflow_y": "auto"]],
            ["op": "create", "id": 3, "kind": "input", "props": ["type": "text", "value": "hello"]],
            ["op": "create", "id": 4, "kind": "input", "props": ["type": "text", "value": "far"]],
            ["op": "children", "id": 2, "ids": [3, 4]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 600.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 600.0],
            ["op": "content", "id": 2, "w": 398.0, "h": 900.0],
            ["op": "frame", "id": 3, "x": 16.0, "y": 500.0, "w": 382.0, "h": 44.0],
            ["op": "fieldContent", "id": 3, "rect": [12.0, 6.0, 358.0, 32.0]],
            ["op": "frame", "id": 4, "x": 420.0, "y": 500.0, "w": 200.0, "h": 44.0],
            ["op": "fieldContent", "id": 4, "rect": [12.0, 6.0, 176.0, 32.0]],
        ]))
        window.layoutIfNeeded()
        let scroll = try XCTUnwrap(p.views[2]?.scroll)
        let node3 = try XCTUnwrap(p.views[3]), node4 = try XCTUnwrap(p.views[4])
        let field3 = try XCTUnwrap(node3.field)
        XCTAssertLessThanOrEqual(field3.convert(field3.editingRect(forBounds: field3.bounds), to: scroll).maxX, 390,
                                 "field editing area fits inside 390pt scrollport while border box reaches 398")
        XCTAssertGreaterThan(scroll.contentSize.width, scroll.bounds.width, "trailing chrome creates horizontal scroll range")

        // Simulate bottom keyboard inset covering y = 360..600 (240pt bottom inset).
        scroll.contentInset.bottom = 240
        scroll.contentOffset = .zero
        p.reveal(node3)
        XCTAssertGreaterThan(scroll.contentOffset.y, 100, "field revealed vertically above keyboard")
        XCTAssertEqual(scroll.contentOffset.x, 0, accuracy: 0.5, "contentOffset.x stays 0 when editing area already fits")

        // Also check the writer-held path (`showWriterHeld`).
        scroll.writtenWhole = true
        scroll.contentOffset = .zero
        p.reveal(node3)
        XCTAssertGreaterThan(scroll.contentOffset.y, 100, "writer-held path reveals field vertically")
        XCTAssertEqual(scroll.contentOffset.x, 0, accuracy: 0.5, "writer-held path keeps contentOffset.x at 0")
        scroll.writtenWhole = false

        // Positive control: when the editing area itself lies past the scrollport, reveal scrolls x.
        p.apply(wireBatch([["op": "content", "id": 2, "w": 640.0, "h": 900.0]]))
        scroll.contentOffset = .zero
        p.reveal(node4)
        XCTAssertGreaterThan(scroll.contentOffset.x, 100, "off-port editing area still reveals horizontally")
    }

    /// A target taller than the visible port converges to the `UIScrollView.scrollRectToVisible`
    /// fixed point (far edge aligned to the port's far edge) without alternating between top and
    /// bottom across repeated reveal passes over a grouped list or scroll view.
    func testRevealOnTallTargetConvergesWithoutAlternating() throws {
        // Measure UIKit's converged fixed point for a 300 pt rect in a 200 pt scroll view.
        let oracle = UIScrollView(frame: CGRect(x: 0, y: 0, width: 300, height: 200))
        oracle.contentSize = CGSize(width: 300, height: 1200)
        oracle.contentOffset = .zero
        let rect = CGRect(x: 0, y: 400, width: 300, height: 300)
        oracle.scrollRectToVisible(rect, animated: false)
        let firstOracleY = oracle.contentOffset.y
        oracle.scrollRectToVisible(rect, animated: false)
        XCTAssertEqual(oracle.contentOffset.y, firstOracleY, accuracy: 0.5, "UIKit's scrollRectToVisible fixed point")
        XCTAssertEqual(firstOracleY, 500, accuracy: 0.5)

        let session = ExactApp.shared.makeSession(label: "reveal-tall-target")
        let p = session.presenter
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 200)
        let window = UIWindow(frame: p.viewport.frame)
        window.addSubview(p.viewport)
        window.isHidden = false
        defer { window.isHidden = true; session.destroy() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "input", "props": ["multiline": "true"]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "content", "id": 2, "w": 300.0, "h": 1200.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 300.0, "h": 1200.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 400.0, "w": 300.0, "h": 300.0],
        ]))
        let scroll = try XCTUnwrap(p.views[2]?.scroll)
        let tall = try XCTUnwrap(p.views[4])

        // Verify both plain `show` and writer-held `showWriterHeld` converge across 3 passes from every start.
        for writerHeld in [false, true] {
            scroll.writtenWhole = writerHeld
            for startY in [CGFloat(0), 450, 500, 800] {
                scroll.contentOffset = CGPoint(x: 0, y: startY)
                p.reveal(tall)
                let after1 = scroll.contentOffset.y
                XCTAssertEqual(after1, firstOracleY, accuracy: 0.5, "writerHeld=\(writerHeld) start=\(startY) pass 1")
                p.reveal(tall)
                XCTAssertEqual(scroll.contentOffset.y, after1, accuracy: 0.5, "writerHeld=\(writerHeld) start=\(startY) pass 2 stays fixed")
                p.reveal(tall)
                XCTAssertEqual(scroll.contentOffset.y, after1, accuracy: 0.5, "writerHeld=\(writerHeld) start=\(startY) pass 3 stays fixed")
            }
        }
        scroll.writtenWhole = false

        // Grouped list (`GroupedScroller`): the 3-pass loop inside a single `reveal` must converge without alternating.
        let layout = UICollectionViewFlowLayout()
        layout.itemSize = CGSize(width: 300, height: 1200)
        let grouped = TallRevealGroupedScroller(frame: CGRect(x: 0, y: 0, width: 300, height: 200), collectionViewLayout: layout)
        grouped.contentSize = CGSize(width: 300, height: 1200)
        window.addSubview(grouped)
        defer { grouped.removeFromSuperview() }
        let groupedField = NodeView(id: 99, kind: "input", presenter: p)
        groupedField.frame = CGRect(x: 0, y: 400, width: 300, height: 300)
        grouped.addSubview(groupedField)
        for startY in [CGFloat(0), 450, 500, 800] {
            grouped.contentOffset = CGPoint(x: 0, y: startY)
            grouped.offsetWrites = []
            p.reveal(groupedField)
            XCTAssertEqual(grouped.contentOffset.y, firstOracleY, accuracy: 0.5, "grouped start=\(startY) settles on fixed point")
            XCTAssertLessThanOrEqual(grouped.offsetWrites.count, 1, "grouped start=\(startY) converges without alternating: \(grouped.offsetWrites)")
        }
    }

}

private final class TallRevealGroupedScroller: UICollectionView, GroupedScroller {
    var scrollingNode: NodeView? { nil }
    var offsetWrites: [CGFloat] = []
    override var contentOffset: CGPoint {
        didSet { if abs(contentOffset.y - oldValue.y) > 0.5 { offsetWrites.append(contentOffset.y) } }
    }
}
private final class KeyboardGuideSampler: NSObject {
    let inspect: () -> Void
    init(_ inspect: @escaping () -> Void) { self.inspect = inspect }
    @objc func sample() { inspect() }
}

private final class KeyboardInputFixture: UIView, UIKeyInput {
    var hasText: Bool { false }
    func insertText(_ text: String) {}
    func deleteBackward() {}
}

extension XCTestCase {
    /// `responder`: the editor the keys are for, if not the fixture's own.
    func setKeyboard(_ presenter: Presenter, top: CGFloat?, responder: UIView? = nil) {
        guard let window = presenter.viewport.window, let parent = presenter.viewport.superview else { return }
        if let view = presenter.session?.view {
            if objc_getAssociatedObject(view, &keyboardFixtureKey) == nil {
                let fixture = KeyboardGuideFixture(presenter)
                objc_setAssociatedObject(view, &keyboardFixtureKey, fixture, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
                addTeardownBlock { [weak view] in
                    fixture.restore()
                    if let view { objc_setAssociatedObject(view, &keyboardFixtureKey, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC) }
                }
            }
            let fixture = objc_getAssociatedObject(view, &keyboardFixtureKey) as! KeyboardGuideFixture
            fixture.top = top
            if let responder { fixture.responder = responder }
            if top != nil { XCTAssertTrue(presenter.hasKeyboardEditor, "the fixture supplies a mounted keyboard responder") }
            presenter.refitKeyboard()
            return
        }
        // These fixtures exercise consumers without a session view or runtime layout.
        // Set their derived keyboard state as we set their viewport and node frames.
        presenter.keyboardTop = top
        let frame = parent.convert(presenter.pageFrame, to: window)
        let overlap = top.map { min(max(0, frame.maxY - max($0, frame.minY)), frame.height) } ?? 0
        if presenter.keyboardPolicy == "overlays-content" {
            presenter.keyboardInset = overlap
            presenter.keyboardToolbars.ride(overlap: overlap)
        } else {
            presenter.setKeyboardInset(overlap)
        }
        if top == nil { presenter.pinnedRoom.release() }
        presenter.navigationHost.primaryRoutes.forEach { $0.fitContentViewport() }
        presenter.menus.rehostPopovers()
        presenter.revealEditorAsTheKeysMove()
    }
}

private var keyboardFixtureKey: UInt8 = 0
// Supply keyboard geometry for single-session consumer tests; lifecycle and handoff tests use UIKit.
private final class KeyboardGuideFixture {
    var top: CGFloat?
    var responder: UIView?
    private let input = KeyboardInputFixture()
    private weak var presenter: Presenter?
    private let frameMethod: Method
    private let actionMethod: Method
    private let frameOriginal: IMP
    private let actionOriginal: IMP
    private var frameReplacement: IMP!
    private var actionReplacement: IMP!

    init(_ presenter: Presenter) {
        self.presenter = presenter
        (presenter.navigationHost.activeRoute?.contentMount ?? presenter.viewport).addSubview(input)
        frameMethod = class_getInstanceMethod(UILayoutGuide.self, #selector(getter: UILayoutGuide.layoutFrame))!
        actionMethod = class_getInstanceMethod(UIApplication.self, #selector(UIApplication.sendAction(_:to:from:for:)))!
        frameOriginal = method_getImplementation(frameMethod)
        actionOriginal = method_getImplementation(actionMethod)
        let frameGetter = unsafeBitCast(frameOriginal, to: (@convention(c) (UILayoutGuide, Selector) -> CGRect).self)
        let action = unsafeBitCast(actionOriginal, to: (@convention(c) (UIApplication, Selector, Selector, AnyObject?, AnyObject?, UIEvent?) -> Bool).self)
        let frameBlock: @convention(block) (UILayoutGuide) -> CGRect = { [weak self] guide in
            // The session's guides, and the window's keyboard sampler, whose keys the owners' updates report
            // (LLP 1123 D7)
            if guide is UIKeyboardLayoutGuide, let self, let container = guide.owningView, let presenter = self.presenter,
               container === presenter.session?.view || container === presenter.session?.view?.keyboardGuideOwner
                   || container === presenter.modalHost.coordinateView
                   || container.window.flatMap(KeyboardSampleIOS.existing(in:))?.isProbe(container) == true {
                let edge = self.top.map { container.convert(CGPoint(x: 0, y: $0), from: container.window).y } ?? container.bounds.maxY
                return CGRect(x: 0, y: edge, width: container.bounds.width, height: max(0, container.bounds.maxY - edge))
            }
            return frameGetter(guide, #selector(getter: UILayoutGuide.layoutFrame))
        }
        let actionBlock: @convention(block) (UIApplication, Selector, AnyObject?, AnyObject?, UIEvent?) -> Bool = { [weak self] app, selector, target, sender, event in
            if target == nil, NSStringFromSelector(selector) == "exactReportFirstResponder", let self {
                let responder: UIView? = self.top == nil ? nil : self.responder ?? self.presenter?.editing?.selectionField ?? self.presenter?.editing?.textArea ?? self.input
                responder?.perform(selector)
                return responder != nil
            }
            return action(app, #selector(UIApplication.sendAction(_:to:from:for:)), selector, target, sender, event)
        }
        frameReplacement = imp_implementationWithBlock(frameBlock)
        actionReplacement = imp_implementationWithBlock(actionBlock)
        method_setImplementation(frameMethod, frameReplacement)
        method_setImplementation(actionMethod, actionReplacement)
    }

    func restore() {
        method_setImplementation(frameMethod, frameOriginal)
        method_setImplementation(actionMethod, actionOriginal)
        imp_removeBlock(frameReplacement)
        imp_removeBlock(actionReplacement)
        input.removeFromSuperview()
    }
}

private final class KeyboardDragScroll: ScrollView {
    var simulatedTracking = false
    override var isTracking: Bool { simulatedTracking }
}

#endif
