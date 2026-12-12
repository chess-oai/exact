#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactDialogs

/// LLP 1123 D7: iOS fitted-sheet transactions on a real
/// `UISheetPresentationController` in a hosted window scene.
final class FittedSheetOwnerIOSTests: XCTestCase {
    private var window: UIWindow?
    private var host: UIViewController?
    private var sessions: [ExactSession] = []

    override func tearDown() {
        for session in sessions { session.destroy() }
        sessions = []
        window?.isHidden = true
        window = nil
        host = nil
        super.tearDown()
    }

    private final class ActivePan: UIPanGestureRecognizer {
        override var state: UIGestureRecognizer.State {
            get { .changed }
            set {}
        }
    }

    private final class Context: NSObject, UISheetPresentationControllerDetentResolutionContext {
        let containerTraitCollection: UITraitCollection
        let maximumDetentValue: CGFloat
        init(_ maximum: CGFloat, verticalSizeClass: UIUserInterfaceSizeClass = .regular) {
            maximumDetentValue = maximum
            containerTraitCollection = UITraitCollection(verticalSizeClass: verticalSizeClass)
        }
    }

    private func until(_ what: String, _ seconds: Double = 5, facts: () -> String = { "" }, _ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(seconds)
        while !done(), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
        let extra = facts()
        XCTAssertTrue(done(), extra.isEmpty ? what : "\(what) (\(extra))")
    }

    private func fixture(_ label: String, in scene: UIWindowScene, planKey: String = "EXACT_FITTED_SHEET_OWNER_PLAN") throws -> ExactSession {
        let env = ProcessInfo.processInfo.environment
        let plan = try Data(contentsOf: URL(fileURLWithPath: try XCTUnwrap(env[planKey], "build.mjs --test --ios compiles \(planKey)")))
        let session = ExactApp.shared.makeSession(label: label)
        sessions.append(session)
        let view = ExactView(session: session)
        let host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.frame = scene.screen.bounds
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        self.window = window
        self.host = host
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        if session.firstDrawMs == nil { session.firstDrawMs = ExactEnv.wall() }
        return session
    }

    private func node(_ session: ExactSession, _ testId: String) throws -> NodeView {
        try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == testId }, "no \(testId)")
    }

    private func tap(_ session: ExactSession, _ testId: String) throws {
        session.presenter.press(try node(session, testId).id)
    }

    private func sheet() -> UIViewController? {
        var top = host?.presentedViewController
        while let next = top?.presentedViewController { top = next }
        return top
    }

    private func hasUnsettledID(_ session: ExactSession, _ id: String) -> Bool {
        session.presenter.views.values.contains { $0.props["testId"] == "unsettled-\(id)" }
    }

    /// Pure `fit-content`: the kernel emits no `content` op for it (`fitContentHeight == nil`),
    /// settles on first presentation at its content height, publishes `AtMost(basis)`, follows content
    /// growth/shrinkage, and clears back to `.size(...)` when `navigationDetent` leaves `fit-content`.
    func testFitContentSheetSettlesOnFirstPresentationAndFollowsContent() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit lays out sheets in a scene window") }
        let session = try fixture("owner-fit-content", in: scene)
        try tap(session, "open-fit")
        until("sheet presented") { self.sheet()?.sheetPresentationController != nil && !session.presenter.modalHost.inTransition }
        let presented = try XCTUnwrap(sheet() as? ModalController)
        let controller = try XCTUnwrap(presented.sheetPresentationController)
        let route = try node(session, "route-fit")
        XCTAssertNil(route.fitContentHeight, "emit_fitted emits no content op")
        if let window = self.window {
            XCTAssertNil(ReadableWidthIOS.view(in: window), "fitted inputs must never attach a ReadableWidthIOS probe directly to UIWindow")
        }
        let detent = { controller.detents.first?.resolvedValue(in: Context(800)) }
        until("settled at 180pt") { detent() == 180 }
        let below = presented.presentationBottomSafeArea
        until("presented view height matches detent + presentationBottomSafeArea") {
            abs(presented.view.bounds.height - (180 + below)) < 1.5
        }
        if case .atMost(let basis)? = session.presenter.owners.told[route.id]?.block.height {
            XCTAssertGreaterThanOrEqual(basis, 180 + below)
        } else {
            XCTFail("expected AtMost block at fitted stop, got \(String(describing: session.presenter.owners.told[route.id]?.block))")
        }

        // Content grows to 320pt.
        try tap(session, "grow-320")
        until("grew to 320pt") { detent() == 320 }
        until("sheet resized to 320 + below") { abs(presented.view.bounds.height - (320 + below)) < 1.5 }

        // Content shrinks to 120pt.
        try tap(session, "shrink-120")
        until("shrunk to 120pt", facts: {
            "detent=\(String(describing: detent())) bounds=\(presented.view.bounds) body=\((try? self.node(session, "fit-body").bounds) ?? .zero)"
        }) { detent() == 120 }
        until("sheet resized to 120 + below") { abs(presented.view.bounds.height - (120 + below)) < 1.5 }

        // Dynamically changing detent off `fit-content` clears fitted state and restores `.size(...)`.
        try tap(session, "switch-large")
        until("switched to large detent") { controller.detents.map(\.identifier) == [.large] }
        until("block restored to exact size") {
            if case .size? = session.presenter.owners.told[route.id]?.block.height { return true }
            return false
        }
    }

    /// Offer UIKit a trial at half the settled height, as `stepOrRefreshFit` offers a candidate.
    @MainActor
    private func offerTrial(_ fitted: FittedSheetTransaction, on controller: UISheetPresentationController, below: CGFloat) throws -> CGFloat {
        let trial = try XCTUnwrap(fitted.acceptedValue) / 2
        XCTAssertTrue(fitted.begin(inputs: try XCTUnwrap(fitted.acceptedInputs), maximum: trial, below: below))
        fitted.awaitingSample = true
        controller.invalidateDetents()
        return trial
    }

    /// A refresh while UIKit owes a layout sample for an offered candidate leaves the candidate in
    /// place. The layout picks up the changed inputs and the sheet fits the new content.
    @MainActor
    func testFittedModalWaitsForLayoutBeforeRestartingAfterAnInputChange() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit lays out sheets in a scene window") }
        let session = try fixture("owner-fit-awaiting-layout", in: scene)
        try tap(session, "open-fit")
        until("fitted sheet is presented") { self.sheet()?.sheetPresentationController != nil && !session.presenter.modalHost.inTransition }
        let presented = try XCTUnwrap(sheet() as? ModalController)
        let controller = try XCTUnwrap(presented.sheetPresentationController)
        let fitted = try XCTUnwrap(presented.fitted)
        until("the initial fit settles") { fitted.hasAccepted && !fitted.running && !presented.isMidDragOrTransition }
        let below = presented.presentationBottomSafeArea
        let epoch = try XCTUnwrap(fitted.acceptedInputs).contentEpoch
        let trial = try offerTrial(fitted, on: controller, below: below)

        session.presenter.owners.noteExternalInput()
        XCTAssertEqual(fitted.currentCandidate, trial, "a refresh must leave the trial with UIKit until layout")
        XCTAssertEqual(fitted.acceptedInputs?.contentEpoch, epoch)

        try tap(session, "grow-320")
        until("the sheet fits the grown content", facts: { "bounds=\(presented.view.bounds) accepted=\(String(describing: fitted.acceptedValue))" }) {
            !fitted.running && controller.detents.first?.resolvedValue(in: Context(800)) == 320
                && abs(presented.view.bounds.height - (320 + below)) < 1.5
        }
    }

    /// A layout that arrives mid-drag is the sample UIKit owed even though the drag defers the step,
    /// so the refresh after the drag steps the fit instead of waiting for another layout.
    @MainActor
    func testFittedModalStepsOnTheRefreshAfterALayoutDuringADrag() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit lays out sheets in a scene window") }
        let session = try fixture("owner-fit-layout-during-drag", in: scene)
        try tap(session, "open-fit")
        until("fitted sheet is presented") { self.sheet()?.sheetPresentationController != nil && !session.presenter.modalHost.inTransition }
        let presented = try XCTUnwrap(sheet() as? ModalController)
        let controller = try XCTUnwrap(presented.sheetPresentationController)
        let fitted = try XCTUnwrap(presented.fitted)
        until("the initial fit settles") { fitted.hasAccepted && !fitted.running && !presented.isMidDragOrTransition }
        let settled = try XCTUnwrap(fitted.acceptedValue)
        let below = presented.presentationBottomSafeArea
        let trial = try offerTrial(fitted, on: controller, below: below)

        let container = try XCTUnwrap(controller.containerView)
        let pan = ActivePan()
        container.addGestureRecognizer(pan)
        presented.view.setNeedsLayout()
        presented.view.layoutIfNeeded()
        XCTAssertFalse(fitted.awaitingSample, "the layout during the drag is the sample UIKit owed")
        XCTAssertEqual(fitted.currentCandidate, trial, "the drag defers the step")
        container.removeGestureRecognizer(pan)

        presented.refreshFittedSheet()
        XCTAssertTrue(fitted.currentCandidate != trial || !fitted.running, "the refresh after the drag steps the fit")
        until("the sheet fits its content again", facts: { "bounds=\(presented.view.bounds) accepted=\(String(describing: fitted.acceptedValue))" }) {
            !fitted.running && fitted.acceptedValue == settled && abs(presented.view.bounds.height - (settled + below)) < 1.5
        }
    }

    /// `fit-content large`: opens at `fit-content` (`AtMost`), switches to `.size` at `large`, updates
    /// fitted detent in the background while at `large`, and starts a fresh transaction when returning
    /// to `fit-content`.
    func testFitContentLargeTransitionsBetweenAtMostAndFixedSize() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit lays out sheets in a scene window") }
        let session = try fixture("owner-fit-large", in: scene)
        try tap(session, "open-fit-large")
        until("sheet presented") { self.sheet()?.sheetPresentationController != nil && !session.presenter.modalHost.inTransition }
        let presented = try XCTUnwrap(sheet() as? ModalController)
        let controller = try XCTUnwrap(presented.sheetPresentationController)
        let route = try node(session, "route-fit-large")
        let fitId = UISheetPresentationController.Detent.Identifier("fit-content-0")
        XCTAssertEqual(controller.selectedDetentIdentifier, fitId)
        let detent = { controller.detents.first?.resolvedValue(in: Context(800)) }
        until("opens at 180pt") { detent() == 180 }
        until("publishes AtMost at fit-content") {
            if case .atMost? = session.presenter.owners.told[route.id]?.block.height { return true }
            return false
        }

        // Move to large (simulating user detent selection).
        controller.animateChanges { controller.selectedDetentIdentifier = .large }
        controller.delegate?.sheetPresentationControllerDidChangeSelectedDetentIdentifier?(controller)
        until("publishes exact size at large") {
            if case .size? = session.presenter.owners.told[route.id]?.block.height { return true }
            return false
        }

        // Grow content while resting at large: fitted stop updates without pulling selection off large.
        try tap(session, "large-grow-320")
        until("fitted detent updated to 320 while at large") { detent() == 320 }
        XCTAssertEqual(controller.selectedDetentIdentifier, .large)

        // Return to fit-content: switches back to AtMost and shows 320pt.
        controller.animateChanges { controller.selectedDetentIdentifier = fitId }
        controller.delegate?.sheetPresentationControllerDidChangeSelectedDetentIdentifier?(controller)
        until("publishes AtMost back at fit-content") {
            if case .atMost? = session.presenter.owners.told[route.id]?.block.height { return true }
            return false
        }
        let below = presented.presentationBottomSafeArea
        until("sheet rests at 320 + below") { abs(presented.view.bounds.height - (320 + below)) < 1.5 }
    }

    /// Changing `navigationSelectedDetent` away from `fit-content` starts no fitted transaction and
    /// does not bump `contentEpoch`, while changing it back onto `fit-content` starts a fresh
    /// transaction under the fitted stop's own sample (LLP 1123 D7).
    func testNavigationSelectedDetentAwayFromFitStartsNoTransaction() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit lays out sheets in a scene window") }
        let session = try fixture("owner-selected-detent", in: scene)
        try tap(session, "open-fit-large")
        until("sheet presented") { self.sheet()?.sheetPresentationController != nil && !session.presenter.modalHost.inTransition }
        let presented = try XCTUnwrap(sheet() as? ModalController)
        let controller = try XCTUnwrap(presented.sheetPresentationController)
        let route = try node(session, "route-fit-large")
        let fitId = UISheetPresentationController.Detent.Identifier("fit-content-0")
        let detent = { controller.detents.first?.resolvedValue(in: Context(800)) }
        until("opens at 180pt with AtMost") {
            if case .atMost? = session.presenter.owners.told[route.id]?.block.height { return detent() == 180 }
            return false
        }
        let epochBefore = session.presenter.owners.contentEpoch
        let inputsBefore = MainActor.assumeIsolated { presented.fitted?.acceptedInputs }

        // Hold `large` via `navigationSelectedDetent`: moves off fit-content without bumping `contentEpoch`.
        try tap(session, "select-large")
        until("moved to large with fixed size") {
            if case .size? = session.presenter.owners.told[route.id]?.block.height {
                return controller.selectedDetentIdentifier == .large
            }
            return false
        }
        XCTAssertEqual(session.presenter.owners.contentEpoch, epochBefore, "navigationSelectedDetent-only batch must not bump contentEpoch")
        let stateAtLarge = MainActor.assumeIsolated {
            (running: presented.fitted?.running ?? false, wasFitted: presented.fitted?.wasShowingFitted ?? true, inputs: presented.fitted?.acceptedInputs)
        }
        XCTAssertFalse(stateAtLarge.running)
        XCTAssertFalse(stateAtLarge.wasFitted)
        XCTAssertEqual(stateAtLarge.inputs, inputsBefore)

        // Hold `fit-content` again: returns to fitted stop and republishes AtMost.
        try tap(session, "select-fit")
        until("returned to fit-content with AtMost") {
            if case .atMost? = session.presenter.owners.told[route.id]?.block.height {
                return controller.selectedDetentIdentifier == fitId
            }
            return false
        }
        let wasFittedBack = MainActor.assumeIsolated { presented.fitted?.wasShowingFitted == true }
        XCTAssertTrue(wasFittedBack)
    }

    /// Dynamically switching an already-presented `large` sheet onto `fit-content` must keep its
    /// existing host block while the new transaction runs (never sending `block == nil`) and then
    /// settle at `180pt` with `AtMost` (LLP 1123 D7).
    func testSwitchingAlreadyPresentedLargeSheetOntoFitContentKeepsBlock() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit lays out sheets in a scene window") }
        let session = try fixture("owner-large-to-fit", in: scene)
        try tap(session, "open-start-large")
        until("large sheet presented") { self.sheet()?.sheetPresentationController != nil && !session.presenter.modalHost.inTransition }
        let presented = try XCTUnwrap(sheet() as? ModalController)
        let controller = try XCTUnwrap(presented.sheetPresentationController)
        let route = try node(session, "route-start-large")
        until("placed as large fixed size") {
            if case .size? = session.presenter.owners.told[route.id]?.block.height { return true }
            return false
        }

        // Switch dynamically from `large` onto `fit-content`: block must remain present and settle at 180pt.
        try tap(session, "switch-to-fit")
        XCTAssertNotNil(session.presenter.owners.told[route.id], "already-placed route must not drop its block on waitFirst")
        let detent = { controller.detents.first?.resolvedValue(in: Context(800)) }
        until("settled at 180pt with AtMost") {
            XCTAssertNotNil(session.presenter.owners.told[route.id], "block stayed placed across transition")
            if case .atMost? = session.presenter.owners.told[route.id]?.block.height {
                return detent() == 180
            }
            return false
        }
        let below = presented.presentationBottomSafeArea
        until("sheet height at 180 + below") { abs(presented.view.bounds.height - (180 + below)) < 1.5 }
    }

    /// Terminal `medium fit-content`: drops `medium` on first presentation when content is short (restarting
    /// under the fitted stop's own sample), restores `medium` and grabber when content grows past it, and
    /// clamps selection back to `fit-content` when content shrinks again while resting at `medium`.
    func testTerminalFitContentDropsPrecedingStopRestoresAndClamps() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit lays out sheets in a scene window") }
        let session = try fixture("owner-terminal-fit", in: scene)
        try tap(session, "open-terminal")
        until("sheet presented") { self.sheet()?.sheetPresentationController != nil && !session.presenter.modalHost.inTransition }
        let presented = try XCTUnwrap(sheet() as? ModalController)
        let controller = try XCTUnwrap(presented.sheetPresentationController)
        let mediumId = UISheetPresentationController.Detent.Identifier("authored-0")
        let fitId = UISheetPresentationController.Detent.Identifier("fit-content-1")
        let fitDetent = { controller.detents.last?.resolvedValue(in: Context(800)) }

        // Initial 180pt < medium: medium dropped, selection moved to fit-content, grabber hidden.
        until("short terminal settles at 180 and drops medium") {
            fitDetent() == 180 && controller.selectedDetentIdentifier == fitId && !controller.prefersGrabberVisible
        }
        let below = presented.presentationBottomSafeArea
        until("sheet height at 180 + below") { abs(presented.view.bounds.height - (180 + below)) < 1.5 }

        // Grow to 540pt (> medium): medium reappears and grabber becomes visible.
        try tap(session, "terminal-grow-540")
        until("grown terminal reaches 540 with grabber") {
            fitDetent() == 540 && controller.prefersGrabberVisible
        }

        // Move selection to medium, then shrink to 160pt: medium drops and selection returns to fit-content.
        controller.animateChanges { controller.selectedDetentIdentifier = mediumId }
        controller.delegate?.sheetPresentationControllerDidChangeSelectedDetentIdentifier?(controller)
        until("at medium") { controller.selectedDetentIdentifier == mediumId }

        try tap(session, "terminal-shrink-160")
        until("shrunk terminal clamps back to fit-content at 160") {
            fitDetent() == 160 && controller.selectedDetentIdentifier == fitId && !controller.prefersGrabberVisible
        }
    }

    /// Fitted sheet with a lifted UIKit navigation bar and a safe-area-corners reader settles cleanly
    /// with `exactSafeAreaUnsettled()` empty and no double-counted bottom safe area.
    func testFittedSheetWithBarAndSafeAreaReaderSettlesUnsettledEmpty() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit lays out sheets in a scene window") }
        let session = try fixture("owner-reader-fit", in: scene)
        try tap(session, "open-reader")
        until("sheet presented") { self.sheet()?.sheetPresentationController != nil && !session.presenter.modalHost.inTransition }
        let presented = try XCTUnwrap(sheet() as? ModalController)
        let controller = try XCTUnwrap(presented.sheetPresentationController)
        let readerBox = try node(session, "reader-box")
        let detent = { controller.detents.first?.resolvedValue(in: Context(800)) }
        until("reader sheet settles above bar + 140 inner") {
            guard let v = detent() else { return false }
            let settled = MainActor.assumeIsolated { presented.fitted?.settled == true }
            return v >= 140 && readerBox.bounds.height >= 140 && settled
        }
        let unsettled = try node(session, "reader-unsettled")
        let readerInner = try node(session, "reader-inner")
        until("unsettled count stays 0") { unsettled.props["text"] == "0" }
        let resolved = try XCTUnwrap(detent())
        let navBarH = (presented.sheetNavigation as? UINavigationController)?.navigationBar.frame.height ?? 0
        XCTAssertGreaterThan(navBarH, 0, "sheet lifted its header into UIKit's navigation bar")
        let routeView = try XCTUnwrap(presented.sheetRootRoute?.surface)
        let expectedTopSafe = routeView.safeAreaInsets.top
        XCTAssertGreaterThanOrEqual(expectedTopSafe, navBarH)
        let expected = (expectedTopSafe + readerInner.bounds.height + unsettled.bounds.height).rounded(.up)
        XCTAssertEqual(resolved, expected, accuracy: 1.5)
        XCTAssertEqual(readerBox.bounds.height, expected, accuracy: 1.5)
    }

    /// An unsettled fitted route (whose observation reader oscillates in the top band) lists the route
    /// in `exactSafeAreaUnsettled()` and clears it when leaving `fit-content` or dismissing (LLP 1123 D7).
    func testUnsettledFittedRouteListsInExactSafeAreaUnsettledAndClears() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit lays out sheets in a scene window") }
        let session = try fixture("owner-unsettled-fit", in: scene)
        try tap(session, "open-osc")
        until("osc sheet presented") { self.sheet()?.sheetPresentationController != nil && !session.presenter.modalHost.inTransition }
        let presented = try XCTUnwrap(sheet() as? ModalController)
        until("fitted transaction ends unsettled and lists route-osc in exactSafeAreaUnsettled()", facts: {
            let state = MainActor.assumeIsolated {
                "hasAccepted=\(String(describing: presented.fitted?.hasAccepted)) settled=\(String(describing: presented.fitted?.settled)) running=\(String(describing: presented.fitted?.running))"
            }
            let ids = session.presenter.views.values.compactMap { $0.props["testId"] }.filter { $0.hasPrefix("unsettled-") }
            return "\(state) ids=\(ids)"
        }) {
            let endedUnsettled = MainActor.assumeIsolated {
                presented.fitted?.hasAccepted == true && presented.fitted?.settled == false
            }
            return endedUnsettled && self.hasUnsettledID(session, "route-osc")
        }

        // Leaving `fit-content` clears `route-osc` from `exactSafeAreaUnsettled()`.
        try tap(session, "osc-to-large")
        until("route-osc cleared from exactSafeAreaUnsettled() on leaving fit-content") {
            !self.hasUnsettledID(session, "route-osc")
        }

        // Dismiss the sheet cleanly.
        try tap(session, "osc-back")
        until("sheet dismissed") { self.sheet() == nil && !session.presenter.modalHost.inTransition }
        XCTAssertFalse(hasUnsettledID(session, "route-osc"))
    }

    /// Docked keyboard under `resizes-content` adds nothing to the fitted detent value (candidates strip
    /// the keyboard to `.dismissed`) while live publication reports `.shown(docked: true)` and `holdsEditor`.
    func testDockedKeyboardDoesNotGrowFittedValue() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit shows the system keyboard in a scene window") }
        let session = try fixture("owner-keys-fit", in: scene)
        try tap(session, "open-keys")
        until("sheet presented") { self.sheet()?.sheetPresentationController != nil && !session.presenter.modalHost.inTransition }
        let presented = try XCTUnwrap(sheet() as? ModalController)
        let controller = try XCTUnwrap(presented.sheetPresentationController)
        let route = try node(session, "route-keys")
        let detent = { controller.detents.first?.resolvedValue(in: Context(800)) }
        until("initial 220pt") { detent() == 220 }
        let field = try XCTUnwrap(try node(session, "keys-field").field)
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        XCTAssertTrue(field.becomeFirstResponder())
        wait(for: [shown], timeout: 10)
        until("live owner update reports docked keyboard and holdsEditor") {
            guard let update = session.presenter.owners.toldUpdates[route.id],
                  case .shown(let sample) = update.keyboard else { return false }
            return sample.docked && update.holdsEditor
        }
        XCTAssertEqual(detent(), 220, "docked keyboard must add nothing to the fitted detent value")
        let hidden = expectation(forNotification: UIResponder.keyboardDidHideNotification, object: nil)
        XCTAssertTrue(field.resignFirstResponder())
        wait(for: [hidden], timeout: 10)
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        XCTAssertEqual(detent(), 220, "fitted detent stays 220pt after keyboard dismisses")
    }

    /// `<dialog navigationDetent="fit-content large">`: the kernel emits no `content` op for it
    /// and resolves via `FittedSheetTransaction`, following content growth from 100 to 300.
    func testDialogFitContentLarge() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit resolves dialog sheets in a scene window") }
        let session = try fixture("owner-dialog-fit", in: scene, planKey: "EXACT_DIALOG_SHEET_READS_PLAN")
        let p = session.presenter
        p.dialogCommand("showModal", "fitted-rests")
        until("fitted dialog presented") { self.sheet() != nil && !p.menus.inTransition }
        let dialog = try XCTUnwrap(p.views.values.first { $0.props["id"] == "fitted-rests" })
        XCTAssertNil(dialog.fitContentHeight, "emit_fitted emits no content op for the dialog")
        let controller = try XCTUnwrap(sheet()?.sheetPresentationController)
        let fitted = try XCTUnwrap(controller.detents.first)
        XCTAssertEqual(controller.selectedDetentIdentifier, fitted.identifier)
        until("initial dialog content height 100 with AtMost") {
            if case .atMost? = p.owners.told[dialog.id]?.block.height {
                return fitted.resolvedValue(in: Context(800)) == 100
            }
            return false
        }
        try tap(session, "grow-fitted")
        until("dialog content detent grows to 300", facts: {
            "detent=\(String(describing: fitted.resolvedValue(in: Context(800)))) dialog=\(dialog.bounds)"
        }) { fitted.resolvedValue(in: Context(800)) == 300 }
        p.dialogCommand("close", "fitted-rests")
        until("fitted dialog closed") { self.sheet() == nil && !p.menus.inTransition }
    }

    /// The dialog form of `testFittedModalWaitsForLayoutBeforeRestartingAfterAnInputChange`.
    @MainActor
    func testFittedDialogWaitsForLayoutBeforeRestartingAfterAnInputChange() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit resolves dialog sheets in a scene window") }
        let session = try fixture("owner-dialog-fit-awaiting-layout", in: scene, planKey: "EXACT_DIALOG_SHEET_READS_PLAN")
        let p = session.presenter
        p.dialogCommand("showModal", "fitted-rests")
        until("fitted dialog presented") { self.sheet() != nil && !p.menus.inTransition }
        let presented = try XCTUnwrap(sheet() as? DialogSheetController)
        let controller = try XCTUnwrap(presented.sheetPresentationController)
        let fitted = try XCTUnwrap(presented.fitted)
        until("the initial fit settles") { fitted.acceptedValue == 100 && !fitted.running && !presented.isMidDragOrTransition }
        let epoch = try XCTUnwrap(fitted.acceptedInputs).contentEpoch
        let trial = try offerTrial(fitted, on: controller, below: 0)

        p.owners.noteExternalInput()
        XCTAssertEqual(fitted.currentCandidate, trial, "a refresh must leave the trial with UIKit until layout")
        XCTAssertEqual(fitted.acceptedInputs?.contentEpoch, epoch)

        try tap(session, "grow-fitted")
        until("the dialog sheet fits the grown content", facts: { "bounds=\(presented.view.bounds) accepted=\(String(describing: fitted.acceptedValue))" }) {
            !fitted.running && fitted.acceptedValue == 300 && controller.detents.first?.resolvedValue(in: Context(800)) == 300
        }
        p.dialogCommand("close", "fitted-rests")
        until("fitted dialog closed") { self.sheet() == nil && !p.menus.inTransition }
    }

    /// `<dialog navigationDetent="fit-content large">` with a lifted `<header>` bar and a layout-margin
    /// reader: covers the header synchronously so bar height is never double-counted,
    /// supplies UIKit's `OwnerUpdateIOS` (margins/chain/windowMap with zero band), publishes `AtMost`,
    /// and follows content growth.
    func testBarredDialogFitContentWithReaderDoesNotDoubleCountHeader() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit resolves barred dialog sheets in a scene window") }
        let session = try fixture("owner-barred-dialog-fit", in: scene)
        let p = session.presenter
        let dialog = try node(session, "barred-fitted-dialog")
        let dialogId = try XCTUnwrap(dialog.props["id"])
        p.dialogCommand("showModal", dialogId)
        until("barred dialog presented") { self.sheet() != nil && !p.menus.inTransition }
        let nav = try XCTUnwrap(sheet() as? UINavigationController, "barred dialog is presented in a navigation controller")
        let controller = try XCTUnwrap(nav.sheetPresentationController)
        let body = try node(session, "barred-dialog-body")
        let fitted = try XCTUnwrap(controller.detents.first)
        let barH = nav.navigationBar.frame.height
        XCTAssertGreaterThan(barH, 0, "dialog header lifted into navigation bar")
        // The body adds its own plain view margin as padding even when the dialog has cleared the bar
        let padding = try XCTUnwrap(p.owners.toldUpdates[dialog.id]?.margins).plain.top
        let expectedInitial = (140 + padding + barH).rounded(.up)
        until("barred dialog fits the padded body and one header", facts: {
            "detent=\(String(describing: fitted.resolvedValue(in: Context(800)))) expected=\(expectedInitial) barH=\(barH) body=\(body.bounds)"
        }) {
            guard let v = fitted.resolvedValue(in: Context(800)) else { return false }
            if case .atMost? = p.owners.told[dialog.id]?.block.height {
                return abs(v - expectedInitial) < 1.5
            }
            return false
        }
        let update = try XCTUnwrap(p.owners.toldUpdates[dialog.id], "dialog owner update published")
        XCTAssertEqual(update.band, .zero, "dialog scroller already clears band")
        let margins = try XCTUnwrap(update.margins, "dialog owner update carries UIKit margins")
        XCTAssertEqual(margins.root.top, 0, accuracy: 0.5, "cleared barHeight must be stripped from dialog margins.root.top")
        let growButton = try node(session, "barred-dialog-grow")
        XCTAssertEqual(growButton.frame.minY, padding, accuracy: 1.0, "margin-preserving dialog must not double-count barHeight")
        XCTAssertEqual(
            growButton.frame.minX,
            margins.root.left,
            accuracy: 1.0,
            "margin-preserving dialog reads UIKit horizontal root layout margin"
        )

        // Pure UIKit barHeight change (adding a navigationItem prompt while barHidden stays false and
        // contentEpoch is unchanged): fitted detent must detect extraAboveQ change and grow automatically.
        let epochBeforeBarChange = p.owners.contentEpoch
        nav.topViewController?.navigationItem.prompt = "Extra Header Line"
        nav.navigationBar.setNeedsLayout()
        nav.view.setNeedsLayout()
        nav.view.layoutIfNeeded()
        until("dialog bar height increases with prompt", facts: {
            "barH=\(barH) now=\(nav.navigationBar.frame.height)"
        }) { nav.navigationBar.frame.height > barH + 10 }
        let tallBarH = nav.navigationBar.frame.height
        let expectedTallBar = (140 + padding + tallBarH).rounded(.up)
        until("barred dialog detent follows the taller bar without a content batch", facts: {
            "detent=\(String(describing: fitted.resolvedValue(in: Context(800)))) expected=\(expectedTallBar) tallBarH=\(tallBarH) epoch=\(p.owners.contentEpoch)"
        }) {
            guard let v = fitted.resolvedValue(in: Context(800)) else { return false }
            return abs(v - expectedTallBar) < 1.5
        }
        XCTAssertEqual(p.owners.contentEpoch, epochBeforeBarChange, "barHeight change ran without a content batch")

        // Grow body from 140 to 260 under the taller bar.
        try tap(session, "barred-dialog-grow")
        let expectedGrown = (260 + padding + tallBarH).rounded(.up)
        until("barred dialog fits the taller body under the taller bar", facts: {
            "detent=\(String(describing: fitted.resolvedValue(in: Context(800)))) expected=\(expectedGrown)"
        }) {
            guard let v = fitted.resolvedValue(in: Context(800)) else { return false }
            return abs(v - expectedGrown) < 1.5
        }
        p.dialogCommand("close", dialogId)
        until("barred dialog closed") { self.sheet() == nil && !p.menus.inTransition }
    }

    /// Resetting `ModalHost` while an unsettled fitted sheet is open must not leave stale view IDs
    /// queued in `pendingUnsettledClears` for a replacement runtime.
    func testModalHostResetWhileUnsettledLeavesNoPendingUnsettledClears() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit lays out sheets in a scene window") }
        let session = try fixture("owner-reset-modal-clears", in: scene)
        try tap(session, "open-osc")
        until("osc sheet presented") { self.sheet()?.sheetPresentationController != nil && !session.presenter.modalHost.inTransition }
        until("route-osc listed in exactSafeAreaUnsettled()") { self.hasUnsettledID(session, "route-osc") }
        session.presenter.modalHost.reset()
        XCTAssertTrue(
            session.presenter.modalHost.takeClearedFitUnsettled().isEmpty,
            "ModalHost.reset() must leave no pendingUnsettledClears from the dismissed runtime"
        )
    }

    /// Resetting `DialogSheets` while a fitted dialog sheet is open must not leave stale view IDs
    /// queued in `pendingUnsettledClears` for a replacement runtime.
    func testDialogSheetsResetWhileFittedOpenLeavesNoPendingUnsettledClears() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit lays out sheets in a scene window") }
        let session = try fixture("owner-reset-dialog-clears", in: scene)
        let p = session.presenter
        let dialogId = try XCTUnwrap(try node(session, "barred-fitted-dialog").props["id"])
        p.dialogCommand("showModal", dialogId)
        until("barred dialog presented") { self.sheet() != nil && !p.menus.inTransition }
        p.dialogs.reset()
        XCTAssertTrue(
            p.dialogs.takeClearedFitUnsettled().isEmpty,
            "DialogSheets.reset() must leave no pendingUnsettledClears from the dismissed runtime"
        )
    }

    /// While a sheet pan recognizer on `containerView` is actively dragging (`.changed`),
    /// `isMidDrag` is true and `fittedPublication` publishes `.size(...)` instead of `.atMost(...)`
    /// and never adopts `AtMost` carry onto the `.size` layout (LLP 1123 D7).
    func testMidDragPublishesFixedSizeInsteadOfAtMost() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit lays out sheets in a scene window") }
        let session = try fixture("owner-mid-drag", in: scene)
        try tap(session, "open-fit-large")
        until("sheet presented") { self.sheet()?.sheetPresentationController != nil && !session.presenter.modalHost.inTransition }
        let presented = try XCTUnwrap(sheet() as? ModalController)
        let controller = try XCTUnwrap(presented.sheetPresentationController)
        let routeView = try XCTUnwrap(presented.sheetRootRoute?.surface)
        let detent = { controller.detents.first?.resolvedValue(in: Context(800)) }
        until("settled at 180pt") { detent() == 180 }

        let container = try XCTUnwrap(controller.containerView)
        let pan = ActivePan()
        container.addGestureRecognizer(pan)
        defer { container.removeGestureRecognizer(pan) }
        XCTAssertTrue(presented.isMidDrag, "containerView pan in .changed state marks sheet mid-drag")
        let dragBlock = CGRect(x: 0, y: 0, width: routeView.bounds.width, height: 340)
        if case .publish(let hostBlock, _, let adopt)? = presented.fittedPublication(view: routeView, block: dragBlock) {
            XCTAssertEqual(hostBlock, .size(dragBlock.size), "mid-drag publishes exact allocation height")
            XCTAssertNotEqual(adopt, true, "mid-drag must not adopt AtMost trial carry onto .size layout")
        } else {
            XCTFail("expected .publish during mid-drag")
        }

        container.removeGestureRecognizer(pan)
        XCTAssertFalse(presented.isMidDrag)
        if case .publish(let hostBlock, _, _)? = presented.fittedPublication(view: routeView, block: dragBlock) {
            if case .atMost = hostBlock.height {
                // Resting at fitted stop restores AtMost publication.
            } else {
                XCTFail("expected AtMost after drag ends, got \(hostBlock)")
            }
        } else {
            XCTFail("expected .publish after drag ends")
        }
    }
}
#endif
