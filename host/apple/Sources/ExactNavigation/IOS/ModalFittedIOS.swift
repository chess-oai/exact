// @ref LLP 1123 D7 — iOS fitted-sheet transaction wiring on `ModalController` and `ModalHost`.
#if os(iOS)
import UIKit
import ExactKit

extension ModalController {
    /// The sheet's own root route controller inside its navigation controller.
    var sheetRootRoute: RouteController? {
        if let nav = sheetNavigation as? UINavigationController {
            return nav.viewControllers.first as? RouteController
        }
        return sheetNavigation as? RouteController
    }

    /// Whether UIKit's sheet is currently selecting its `fit-content` stop.
    var isShowingFittedStop: Bool {
        guard isSheet, let sheet = sheetPresentationController,
              let fitId = SheetDetents.fitContentIdentifier(in: detentValue) else { return false }
        return (sheet.selectedDetentIdentifier ?? sheet.detents.first?.identifier) == fitId
    }

    /// Whether the user is actively dragging the sheet between detents (publishes allocation height).
    var isMidDrag: Bool {
        guard !settlingInitialFit, let sheet = sheetPresentationController else { return false }
        return FittedSheetTransaction.isSheetDragging(sheet, rootView: viewIfLoaded)
    }

    /// Whether the sheet is actively dragged or in a presentation/navigation transition where
    /// LLP 1123 D7 forbids starting a new fitted transaction.
    var isMidDragOrTransition: Bool {
        // Pure query: initial setup runs synchronously inside presentation, so re-entry drops nothing.
        guard !settlingInitialFit else { return false }
        if isBeingPresented || isBeingDismissed { return true }
        if (sheetNavigation as? UINavigationController)?.transitionCoordinator != nil { return true }
        return isMidDrag
    }

    /// The platform's maximum detent value for this sheet.
    func resolvedMaximumDetent(on sheet: UISheetPresentationController) -> CGFloat {
        let maxH = observedMaximum
            ?? sheet.containerView?.safeAreaLayoutGuide.layoutFrame.height
            ?? viewIfLoaded?.window?.safeAreaLayoutGuide.layoutFrame.height
            ?? 0
        return max(0, maxH)
    }

    /// Clear cached `observedMaximum` when the presentation container resizes (rotation / window resize),
    /// ignoring vertical detent changes of the sheet itself. Returns true when invalidated.
    @discardableResult
    func checkContainerSizeChange() -> Bool {
        guard let sheet = sheetPresentationController,
              let size = sheet.containerView?.bounds.size ?? viewIfLoaded?.window?.bounds.size,
              size.width > 0, size.height > 0 else { return false }
        let changed = lastContainerSize != .zero
            && (abs(size.width - lastContainerSize.width) > 0.5 || abs(size.height - lastContainerSize.height) > 0.5)
        lastContainerSize = size
        if changed {
            invalidateMaximumForFit()
        }
        return changed
    }

    /// Drop cached `observedMaximum`, invalidate detents, and defer stepping until UIKit's resolver
    /// supplies the real `context.maximumDetentValue` instead of stepping against the fallback height.
    func invalidateMaximumForFit() {
        observedMaximum = nil
        guard let sheet = sheetPresentationController else { return }
        sheet.invalidateDetents()
        sheet.containerView?.setNeedsLayout()
        viewIfLoaded?.setNeedsLayout()
        guard !waitingForMaximumRefresh else { return }
        waitingForMaximumRefresh = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.waitingForMaximumRefresh = false
            guard self.fitted != nil else { return }
            if self.observedMaximum == nil, !self.isMidDragOrTransition,
               let container = self.sheetPresentationController?.containerView, container.window != nil {
                container.layoutIfNeeded()
            }
            self.refreshFittedSheet()
        }
    }

    /// Bottom safe area UIKit adds below a custom detent on an edge-attached sheet (0 for floating/centered
    /// sheets), read from `ModalController.view` outside the child `UINavigationController` so an inner
    /// toolbar is never subtracted (LLP 1123 D7).
    var presentationBottomSafeArea: CGFloat {
        max(0, viewIfLoaded?.safeAreaInsets.bottom ?? 0)
    }

    /// Lifted header/toolbar covers on `routeController` for private-copy trial layout (so a header lifted
    /// into UIKit's bar is not measured twice before `deliverCovers` runs).
    private func liftedCovers(of routeController: RouteController) -> [(UInt32, UInt32)] {
        routeController.coveredBarNodes.map { node in
            let kind: UInt32 = NavigationHost.cover(of: node, in: routeController) == .bar ? 26 : 2
            return (node.id, kind)
        }
    }

    /// Independent inputs snapshot for `FittedSheetTransaction` (LLP 1123 D7, "What starts one").
    private func makeFitInputs(
        route: NodeView,
        routeController: RouteController,
        routeView: UIView,
        sheet: UISheetPresentationController,
        maximum: CGFloat
    ) -> FittedSheetTransaction.Inputs? {
        guard let presenter = host?.presenter else { return nil }
        let nav = sheetNavigation as? UINavigationController
        let covers = liftedCovers(of: routeController).map(\.0).sorted()
        return FittedSheetTransaction.Inputs(
            presenter: presenter,
            node: route,
            detent: detentValue,
            grabber: grabberValue,
            maximum: maximum,
            containerWidth: viewIfLoaded?.bounds.width ?? routeView.bounds.width,
            barHidden: nav?.isNavigationBarHidden ?? true,
            toolbarHidden: nav?.isToolbarHidden ?? true,
            liftedCovers: covers,
            controller: routeController,
            traits: routeView.traitCollection,
            rtl: routeView.effectiveUserInterfaceLayoutDirection == .rightToLeft,
            window: routeView.window
        )
    }

    /// Reconcile terminal `fit-content` static stops, grabber, undimmed detent, selection, and sheet surface
    /// once a fitted transaction ends, strictly outside UIKit's resolver (LLP 1123 D7).
    private func reconcileAfterFit(
        on sheet: UISheetPresentationController,
        route: NodeView,
        maximum: CGFloat
    ) {
        let owner = "route \"\(route.props["navigationKey"] ?? "")\""
        if SheetDetents.hasTerminalContent(detentValue) {
            SheetDetents.syncTerminalContent(
                on: sheet,
                node: route,
                owner: owner,
                maximum: maximum,
                grabber: grabberValue,
                scrollExpands: choices.scrollExpands,
                undimmed: choices.undimmed,
                fitted: fitted
            )
        } else {
            let active = SheetDetents.activeSummary(for: route, on: sheet, maximum: maximum, fitted: fitted)
            SheetDetents.updateGrabber(grabberValue, on: sheet, activeCount: active.activeCount, scrollExpands: choices.scrollExpands)
            sheet.largestUndimmedDetentIdentifier = SheetDetents.undimmed(choices.undimmed, node: route, owner: owner, active: active)
        }
        paintSurface()
        host?.syncSheetEffects(for: self)
    }

    /// Force an unanimated UIKit layout pass of the sheet presentation and its mounted navigation hierarchy
    /// during first-presentation setup so `routeView.bounds`, bars, and safe areas reflect the candidate.
    private func layoutSheetWithoutAnimation(on sheet: UISheetPresentationController) {
        UIView.performWithoutAnimation {
            if let container = sheet.containerView {
                container.setNeedsLayout()
                container.layoutIfNeeded()
            }
            view.setNeedsLayout()
            view.layoutIfNeeded()
            mount.setNeedsLayout()
            mount.layoutIfNeeded()
        }
    }

    /// First-presentation unanimated setup loop (LLP 1123 D7, "iOS"): repeats candidate measurement,
    /// invalidation, and unanimated layout until the first fitted transaction settles or ends, restarting
    /// under the fitted stop's own sample if terminal `fit-content` moves selection onto it (or if an
    /// independent input changes before acceptance), then publishes once before the sheet is drawn.
    func settleInitialFit() {
        guard let fitted, !fitted.hasAccepted, !settlingInitialFit,
              isSheet, let sheet = sheetPresentationController,
              let route, let routeController = sheetRootRoute,
              let host, let session = host.presenter.session,
              session.state != .destroyed, !host.presenter.applying else { return }
        if FittedSheetTransaction.isServingMain {
            DispatchQueue.main.async { [weak self] in self?.refreshFittedSheet() }
            return
        }
        settlingInitialFit = true
        defer { settlingInitialFit = false }
        var finishedCleanly = false
        UIView.performWithoutAnimation {
            layoutSheetWithoutAnimation(on: sheet)
            let routeView = routeController.surface
            guard routeView.window != nil, routeView.bounds.width > 0 else { return }
            let maxH = resolvedMaximumDetent(on: sheet)
            guard maxH > 0 else { return }
            let presenter = host.presenter
            var iterations = 0
            var lastInputs: FittedSheetTransaction.Inputs?
            while iterations < 32 {
                iterations += 1
                let curMax = resolvedMaximumDetent(on: sheet)
                guard curMax > 0, routeView.bounds.width > 0,
                      let inputs = makeFitInputs(route: route, routeController: routeController, routeView: routeView, sheet: sheet, maximum: curMax) else { break }
                lastInputs = inputs
                let below = presentationBottomSafeArea
                let shownFitted = isShowingFittedStop
                if !fitted.running {
                    let seedMoved = fitted.begin(inputs: inputs, maximum: curMax, below: below)
                    if seedMoved && shownFitted {
                        sheet.invalidateDetents()
                        layoutSheetWithoutAnimation(on: sheet)
                        continue
                    }
                }
                let liveUpdate = presenter.owners.sampleOwner(controller: routeController, view: routeView, writeOrdinaryBand: false)
                let outcome = fitted.step(
                    runtime: session.runtime,
                    view: route.id,
                    maximum: curMax,
                    below: below,
                    width: routeView.bounds.width,
                    covers: liftedCovers(of: routeController),
                    liveUpdate: liveUpdate,
                    shownFitted: shownFitted
                )
                switch outcome {
                case .busy:
                    session.whenIdle { [weak self] in self?.refreshFittedSheet() }
                    return
                case .refused:
                    if lastInitialFitRefusalInputs != inputs {
                        lastInitialFitRefusalInputs = inputs
                        initialFitRetries = 0
                    }
                    if initialFitRetries < 4 {
                        initialFitRetries += 1
                        session.whenIdle { [weak self] in self?.refreshFittedSheet() }
                    }
                    return
                case .nextCandidate:
                    initialFitRetries = 0
                    lastInitialFitRefusalInputs = nil
                    sheet.invalidateDetents()
                    layoutSheetWithoutAnimation(on: sheet)
                case .finished(_, _, _, let changed):
                    let prevSelected = sheet.selectedDetentIdentifier
                    reconcileAfterFit(on: sheet, route: route, maximum: curMax)
                    let movedSelection = sheet.selectedDetentIdentifier != prevSelected
                    if changed || movedSelection {
                        sheet.invalidateDetents()
                        layoutSheetWithoutAnimation(on: sheet)
                    }
                    let nowFitted = isShowingFittedStop
                    if !shownFitted && nowFitted {
                        // Terminal `fit-content` dropped the stop shown and moved selection to `fit-content`:
                        // begin a fresh transaction under the fitted stop's own sample (D7).
                        fitted.wasShowingFitted = true
                        let nextMax = resolvedMaximumDetent(on: sheet)
                        if nextMax > 0,
                           let nextInputs = makeFitInputs(route: route, routeController: routeController, routeView: routeView, sheet: sheet, maximum: nextMax) {
                            let seedMoved = fitted.begin(inputs: nextInputs, maximum: nextMax, below: presentationBottomSafeArea)
                            if seedMoved {
                                sheet.invalidateDetents()
                                layoutSheetWithoutAnimation(on: sheet)
                            }
                            continue
                        }
                    }
                    let finalMax = resolvedMaximumDetent(on: sheet)
                    if finalMax > 0,
                       let finalInputs = makeFitInputs(route: route, routeController: routeController, routeView: routeView, sheet: sheet, maximum: finalMax),
                       finalInputs != fitted.acceptedInputs {
                        let seedMoved = fitted.begin(inputs: finalInputs, maximum: finalMax, below: presentationBottomSafeArea)
                        if seedMoved && nowFitted {
                            sheet.invalidateDetents()
                            layoutSheetWithoutAnimation(on: sheet)
                        }
                        continue
                    }
                    fitted.wasShowingFitted = nowFitted
                    initialFitRetries = 0
                    lastInitialFitRefusalInputs = nil
                    finishedCleanly = true
                    return
                }
            }
            if !finishedCleanly, !fitted.hasAccepted || fitted.running {
                fitted.cancel()
                if let lastInputs, lastInitialFitRefusalInputs != lastInputs {
                    lastInitialFitRefusalInputs = lastInputs
                    initialFitRetries = 0
                }
                if initialFitRetries < 4 {
                    initialFitRetries += 1
                    session.whenIdle { [weak self] in self?.refreshFittedSheet() }
                }
            }
        }
        settlingInitialFit = false
        if finishedCleanly, fitted.hasAccepted, !fitted.running {
            host.presenter.owners.publish()
        }
    }

    /// Called from `viewDidLayoutSubviews` before `owners.publish()`.
    func fittedDidLayoutSubviews() {
        guard let fitted else { return }
        // Re-entry from `settleInitialFit`'s synchronous `layoutIfNeeded` loses nothing: the loop samples every pass and rechecks final inputs.
        if settlingInitialFit { return }
        if steppingFit {
            sawLayoutDuringStep = true
            return
        }
        SafeAreaSteps.react(self) { [weak self] in
            guard let self, let fitted = self.fitted else { return }
            // Re-entry while `settleInitialFit` owns the unanimated layout loop loses nothing: it re-reads geometry before finishing.
            if self.settlingInitialFit { return }
            if self.steppingFit {
                self.sawLayoutDuringStep = true
                return
            }
            if self.checkContainerSizeChange() {
                if !fitted.hasAccepted {
                    self.settleInitialFit()
                }
                return
            }
            if !fitted.hasAccepted {
                self.settleInitialFit()
                return
            }
            self.stepOrRefreshFit(fromLayout: true, selectionChanged: false)
        }
    }

    /// Called after a batch lands, traits change, presentation ends, or `updateSheet` changes detents.
    func refreshFittedSheet() {
        guard fitted != nil else { return }
        SafeAreaSteps.react(self) { [weak self] in
            guard let self, let fitted = self.fitted else { return }
            if !fitted.hasAccepted {
                self.settleInitialFit()
                return
            }
            self.stepOrRefreshFit(fromLayout: false, selectionChanged: false)
        }
    }

    /// Called when UIKit reports `sheetPresentationControllerDidChangeSelectedDetentIdentifier`.
    func selectedDetentChangedForFit() {
        guard let fitted, fitted.hasAccepted else { return }
        SafeAreaSteps.react(self) { [weak self] in
            guard let self, let fitted = self.fitted, fitted.hasAccepted else { return }
            self.stepOrRefreshFit(fromLayout: false, selectionChanged: true)
        }
    }

    private func animateSheetChanges(on sheet: UISheetPresentationController, _ work: @escaping () -> Void) {
        if viewIfLoaded?.window != nil, !ExactEnv.agentFreezes {
            sheet.animateChanges(work)
        } else {
            work()
        }
    }

    private func scheduleNextSampleIfLaidOut() {
        if sawLayoutDuringStep {
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                SafeAreaSteps.react(self) { [weak self] in
                    self?.stepOrRefreshFit(fromLayout: true, selectionChanged: false)
                }
            }
        } else {
            viewIfLoaded?.setNeedsLayout()
        }
    }

    /// Evaluate at most ONE candidate for the current UIKit sample after first presentation (LLP 1123 D7).
    private func stepOrRefreshFit(fromLayout: Bool, selectionChanged: Bool) {
        guard let fitted, fitted.hasAccepted, !settlingInitialFit, !steppingFit,
              isSheet, let sheet = sheetPresentationController,
              let route, let routeController = sheetRootRoute,
              let host, let session = host.presenter.session,
              session.state != .destroyed else { return }
        if fromLayout {
            // This layout is the sample UIKit owed, even if a check below defers the step. A later
            // refresh then steps against it instead of waiting for a layout nothing has requested.
            fitted.awaitingSample = false
        } else if fitted.awaitingSample {
            // Restarting before UIKit lays out the offered candidate would invalidate detents again.
            // That layout reads the latest inputs and restarts there if they changed.
            viewIfLoaded?.setNeedsLayout()
            return
        }
        guard !host.presenter.applying else { return }
        if FittedSheetTransaction.isServingMain {
            DispatchQueue.main.async { [weak self] in self?.refreshFittedSheet() }
            return
        }
        let routeView = routeController.surface
        guard routeView.window != nil, routeView.bounds.width > 0 else { return }
        if waitingForMaximumRefresh && observedMaximum == nil { return }
        let maxH = resolvedMaximumDetent(on: sheet)
        guard maxH > 0 else { return }
        if isMidDragOrTransition {
            // Only clear `wasShowingFitted` when moving away from `fit-content` during a drag/transition;
            // never mark it true until a transaction under the fitted stop's own sample begins (D7).
            if !fitted.running && selectionChanged && !isShowingFittedStop {
                fitted.wasShowingFitted = false
            }
            return
        }
        guard let inputs = makeFitInputs(route: route, routeController: routeController, routeView: routeView, sheet: sheet, maximum: maxH) else { return }
        let below = presentationBottomSafeArea
        let shownFitted = isShowingFittedStop
        let movedToFitted = !fitted.wasShowingFitted && shownFitted
        steppingFit = true
        sawLayoutDuringStep = false
        defer { steppingFit = false }
        if fitted.running {
            if inputs != fitted.acceptedInputs {
                // Independent input changed mid-transaction: discard running rounds/history and restart (D7).
                let seedMoved = fitted.begin(inputs: inputs, maximum: maxH, below: below)
                if seedMoved && shownFitted {
                    fitted.awaitingSample = true
                    animateSheetChanges(on: sheet) { sheet.invalidateDetents() }
                    scheduleNextSampleIfLaidOut()
                    return
                }
            }
        } else {
            guard movedToFitted || inputs != fitted.acceptedInputs else {
                fitted.wasShowingFitted = shownFitted
                return
            }
            fitted.wasShowingFitted = shownFitted
            let seedMoved = fitted.begin(inputs: inputs, maximum: maxH, below: below)
            if shownFitted && (seedMoved || (movedToFitted && !fromLayout)) {
                fitted.awaitingSample = true
                if seedMoved {
                    animateSheetChanges(on: sheet) { sheet.invalidateDetents() }
                }
                scheduleNextSampleIfLaidOut()
                return
            }
        }
        let liveUpdate = host.presenter.owners.sampleOwner(controller: routeController, view: routeView, writeOrdinaryBand: false)
        let outcome = fitted.step(
            runtime: session.runtime,
            view: route.id,
            maximum: maxH,
            below: below,
            width: routeView.bounds.width,
            covers: liftedCovers(of: routeController),
            liveUpdate: liveUpdate,
            shownFitted: shownFitted
        )
        switch outcome {
        case .busy:
            session.whenIdle { [weak self] in self?.refreshFittedSheet() }
            return
        case .refused:
            if lastFitRefusalInputs != inputs {
                lastFitRefusalInputs = inputs
                fitRefusalRetries = 0
            }
            if fitRefusalRetries < 4 {
                fitRefusalRetries += 1
                session.whenIdle { [weak self] in self?.refreshFittedSheet() }
            }
            return
        case .nextCandidate:
            fitRefusalRetries = 0
            lastFitRefusalInputs = nil
            animateSheetChanges(on: sheet) { sheet.invalidateDetents() }
            scheduleNextSampleIfLaidOut()
        case .finished(_, _, _, let changed):
            fitRefusalRetries = 0
            lastFitRefusalInputs = nil
            let prevSelected = sheet.selectedDetentIdentifier
            animateSheetChanges(on: sheet) {
                self.reconcileAfterFit(on: sheet, route: route, maximum: maxH)
                if changed || sheet.selectedDetentIdentifier != prevSelected {
                    sheet.invalidateDetents()
                }
            }
            let nowFitted = isShowingFittedStop
            if !shownFitted && nowFitted {
                // Terminal `fit-content` dropped the shown stop and moved selection onto `fit-content`:
                // start a fresh transaction under the fitted stop's own sample on UIKit's next layout (D7).
                fitted.wasShowingFitted = true
                let nextMax = resolvedMaximumDetent(on: sheet)
                let nextInputs = (nextMax > 0 ? makeFitInputs(route: route, routeController: routeController, routeView: routeView, sheet: sheet, maximum: nextMax) : nil) ?? inputs
                let seedMoved = fitted.begin(inputs: nextInputs, maximum: nextMax > 0 ? nextMax : maxH, below: presentationBottomSafeArea)
                fitted.awaitingSample = true
                if seedMoved {
                    animateSheetChanges(on: sheet) { sheet.invalidateDetents() }
                }
                scheduleNextSampleIfLaidOut()
                return
            }
            let latestMax = resolvedMaximumDetent(on: sheet)
            if latestMax > 0,
               let latestInputs = makeFitInputs(route: route, routeController: routeController, routeView: routeView, sheet: sheet, maximum: latestMax),
               latestInputs != fitted.acceptedInputs {
                fitted.wasShowingFitted = nowFitted
                let seedMoved = fitted.begin(inputs: latestInputs, maximum: latestMax, below: presentationBottomSafeArea)
                fitted.awaitingSample = true
                if seedMoved && nowFitted {
                    animateSheetChanges(on: sheet) { sheet.invalidateDetents() }
                }
                scheduleNextSampleIfLaidOut()
                return
            }
            fitted.wasShowingFitted = nowFitted
            host.presenter.owners.publish()
        }
    }

    /// Publication decision for `OwnersIOS.take()` for this modal's root route (D7).
    func fittedPublication(view: UIView, block: CGRect) -> FittedPublication? {
        if clearFittedOnPublish {
            rolledBackClearFitted = true
            clearFittedOnPublish = false
            return .publish(block: .size(block.size), unsettled: false, adopt: false)
        }
        guard let fitted else { return nil }
        if !fitted.hasAccepted { return .waitFirst }
        if fitted.running { return .holdLast }
        let publish = fitted.takePendingPublish()
        // Entering or resting at the fitted stop publishes `AtMost(basis)` (not during drag or dismissal).
        let atFitted = isShowingFittedStop && !isMidDrag && !isBeingDismissed
        let maxH = fitted.basis > 0 ? fitted.basis : block.height
        let hostBlock: HostBlock = atFitted
            ? HostBlock(width: .size(block.width), height: .atMost(maxH))
            : .size(block.size)
        return .publish(block: hostBlock, unsettled: publish?.unsettled, adopt: publish.map { atFitted && $0.adopt })
    }

    func rollbackFittedPublication() {
        if rolledBackClearFitted {
            clearFittedOnPublish = true
            rolledBackClearFitted = false
        }
        fitted?.restorePendingPublish()
    }

    func commitFittedPublication() {
        rolledBackClearFitted = false
        fitted?.commitPendingPublish()
    }
}

extension ModalHost {
    func fittedPublication(for routeID: UInt32, view: UIView, block: CGRect) -> FittedPublication? {
        guard let layer = layers.first(where: { $0.route.id == routeID }) else { return nil }
        return layer.controller.fittedPublication(view: view, block: block)
    }

    func rollbackFittedPublications() {
        for layer in layers { layer.controller.rollbackFittedPublication() }
    }

    func commitFittedPublications() {
        for layer in layers { layer.controller.commitFittedPublication() }
    }

    func refreshFittedSheets() {
        for layer in layers { layer.controller.refreshFittedSheet() }
    }

    func takeClearedFitUnsettled() -> [UInt32] {
        guard !pendingUnsettledClears.isEmpty else { return [] }
        let activeFitted = Set(layers.compactMap { $0.controller.fitted != nil ? $0.route.id : nil })
        let out = pendingUnsettledClears.subtracting(activeFitted).sorted()
        rolledBackUnsettledClears.formUnion(out)
        pendingUnsettledClears.removeAll()
        return out
    }

    func rollbackClearedFitUnsettled() {
        pendingUnsettledClears.formUnion(rolledBackUnsettledClears)
        rolledBackUnsettledClears.removeAll()
    }

    func commitClearedFitUnsettled() {
        rolledBackUnsettledClears.removeAll()
    }
}
#endif
