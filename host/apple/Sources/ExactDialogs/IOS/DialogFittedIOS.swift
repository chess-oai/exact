// @ref LLP 1123 D7 — iOS fitted-sheet transaction wiring on `DialogSheetController` and `DialogSheets`.
#if os(iOS)
import ExactKit
import UIKit

extension DialogSheetController {
    /// Whether UIKit's sheet is currently selecting its `fit-content` stop.
    var isShowingFittedStop: Bool {
        guard !topLayer, let sheet = presentedSheet,
              let fitId = SheetDetents.fitContentIdentifier(in: authoredDetents) else { return false }
        return (sheet.selectedDetentIdentifier ?? sheet.detents.first?.identifier) == fitId
    }

    var isMidDrag: Bool {
        guard !settlingInitialFit, let sheet = presentedSheet else { return false }
        return FittedSheetTransaction.isSheetDragging(sheet, rootView: (navigationController ?? self).viewIfLoaded)
    }

    var isMidDragOrTransition: Bool {
        // Pure query: initial setup runs synchronously inside presentation, so re-entry drops nothing.
        guard !settlingInitialFit else { return false }
        let presented = navigationController ?? self
        if presented.isBeingPresented || presented.isBeingDismissed { return true }
        return isMidDrag
    }

    func resolvedMaximumDetent(on sheet: UISheetPresentationController) -> CGFloat {
        let maxH = maximumDetentHeight
            ?? sheet.containerView?.safeAreaLayoutGuide.layoutFrame.height
            ?? viewIfLoaded?.window?.safeAreaLayoutGuide.layoutFrame.height
            ?? 0
        return max(0, maxH)
    }

    @discardableResult
    func checkContainerSizeChange() -> Bool {
        guard let sheet = presentedSheet,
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

    func invalidateMaximumForFit() {
        maximumDetentHeight = nil
        guard let sheet = presentedSheet else { return }
        sheet.invalidateDetents()
        sheet.containerView?.setNeedsLayout()
        viewIfLoaded?.setNeedsLayout()
        guard !waitingForMaximumRefresh else { return }
        waitingForMaximumRefresh = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.waitingForMaximumRefresh = false
            guard !self.topLayer, self.fitted != nil else { return }
            if self.maximumDetentHeight == nil, !self.isMidDragOrTransition,
               let container = self.presentedSheet?.containerView, container.window != nil {
                container.layoutIfNeeded()
            }
            self.refreshFittedSheet()
        }
    }

    private var availableWidth: CGFloat {
        let inset = scroller.adjustedContentInset
        return max(0, scroller.bounds.width - inset.left - inset.right)
    }

    private func dialogCovers(for dialog: NodeView) -> [(UInt32, UInt32)] {
        host?.presenter?.navigation.dialogBarCovers(for: dialog) ?? []
    }

    private func makeFitInputs(
        dialog: NodeView,
        sheetMax: CGFloat
    ) -> FittedSheetTransaction.Inputs? {
        guard let presenter = host?.presenter else { return nil }
        let covers = dialogCovers(for: dialog).map(\.0).sorted()
        return FittedSheetTransaction.Inputs(
            presenter: presenter,
            node: dialog,
            detent: authoredDetents,
            grabber: grabber,
            maximum: sheetMax,
            containerWidth: availableWidth,
            extraAbove: barHeight,
            barHidden: navigationController?.isNavigationBarHidden ?? true,
            toolbarHidden: true,
            liftedCovers: covers,
            controller: self,
            traits: scroller.traitCollection,
            rtl: scroller.effectiveUserInterfaceLayoutDirection == .rightToLeft,
            window: scroller.window
        )
    }

    private func reconcileAfterFit(
        on sheet: UISheetPresentationController,
        dialog: NodeView,
        sheetMax: CGFloat
    ) {
        fitted?.extraAbove = barHeight
        let owner = "dialog \"\(dialog.props["id"] ?? "")\""
        if SheetDetents.hasTerminalContent(authoredDetents) {
            SheetDetents.syncTerminalContent(
                on: sheet,
                node: dialog,
                owner: owner,
                maximum: sheetMax,
                grabber: grabber,
                syncUndimmed: false,
                fitted: fitted,
                above: barHeight
            )
        } else {
            let active = SheetDetents.activeSummary(for: dialog, on: sheet, maximum: sheetMax, fitted: fitted, above: barHeight)
            SheetDetents.updateGrabber(grabber, on: sheet, activeCount: active.activeCount)
        }
        paintSurface()
    }

    private func layoutSheetWithoutAnimation(on sheet: UISheetPresentationController) {
        UIView.performWithoutAnimation {
            if let container = sheet.containerView {
                container.setNeedsLayout()
                container.layoutIfNeeded()
            }
            if let nav = navigationController {
                nav.view.setNeedsLayout()
                nav.view.layoutIfNeeded()
            }
            view.setNeedsLayout()
            view.layoutIfNeeded()
        }
    }

    func settleInitialFit() {
        guard !topLayer, let fitted, !fitted.hasAccepted, !settlingInitialFit,
              let sheet = presentedSheet, let dialog,
              let host, let presenter = host.presenter, let session = presenter.session,
              session.state != .destroyed, !presenter.applying else { return }
        if FittedSheetTransaction.isServingMain {
            DispatchQueue.main.async { [weak self] in self?.refreshFittedSheet() }
            return
        }
        settlingInitialFit = true
        defer { settlingInitialFit = false }
        var finishedCleanly = false
        UIView.performWithoutAnimation {
            layoutSheetWithoutAnimation(on: sheet)
            guard scroller.window != nil, availableWidth > 0 else { return }
            let sheetMax = resolvedMaximumDetent(on: sheet)
            guard sheetMax > 0 else { return }
            var iterations = 0
            var lastInputs: FittedSheetTransaction.Inputs?
            while iterations < 32 {
                iterations += 1
                let curMax = resolvedMaximumDetent(on: sheet)
                let width = availableWidth
                let availMax = max(0, curMax - barHeight)
                guard curMax > 0, width > 0,
                      let inputs = makeFitInputs(dialog: dialog, sheetMax: curMax) else { break }
                lastInputs = inputs
                fitted.extraAbove = barHeight
                let shownFitted = isShowingFittedStop
                if !fitted.running {
                    let seedMoved = fitted.begin(inputs: inputs, maximum: availMax, below: 0)
                    if seedMoved && shownFitted {
                        sheet.invalidateDetents()
                        layoutSheetWithoutAnimation(on: sheet)
                        continue
                    }
                }
                let outcome = fitted.step(
                    runtime: session.runtime,
                    view: dialog.id,
                    maximum: availMax,
                    below: 0,
                    width: width,
                    covers: dialogCovers(for: dialog),
                    liveUpdate: sampleDialogOwnerUpdate(),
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
                    reconcileAfterFit(on: sheet, dialog: dialog, sheetMax: curMax)
                    let movedSelection = sheet.selectedDetentIdentifier != prevSelected
                    if changed || movedSelection {
                        sheet.invalidateDetents()
                        layoutSheetWithoutAnimation(on: sheet)
                    }
                    let nowFitted = isShowingFittedStop
                    if !shownFitted && nowFitted {
                        fitted.wasShowingFitted = true
                        let nextMax = resolvedMaximumDetent(on: sheet)
                        let nextAvail = max(0, nextMax - barHeight)
                        if nextMax > 0, availableWidth > 0,
                           let nextInputs = makeFitInputs(dialog: dialog, sheetMax: nextMax) {
                            fitted.extraAbove = barHeight
                            let seedMoved = fitted.begin(inputs: nextInputs, maximum: nextAvail, below: 0)
                            if seedMoved {
                                sheet.invalidateDetents()
                                layoutSheetWithoutAnimation(on: sheet)
                            }
                            continue
                        }
                    }
                    let finalMax = resolvedMaximumDetent(on: sheet)
                    if finalMax > 0,
                       let finalInputs = makeFitInputs(dialog: dialog, sheetMax: finalMax),
                       finalInputs != fitted.acceptedInputs {
                        let finalAvail = max(0, finalMax - barHeight)
                        fitted.extraAbove = barHeight
                        let seedMoved = fitted.begin(inputs: finalInputs, maximum: finalAvail, below: 0)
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
            place()
            host.containingBlockChanged()
        }
    }

    func fittedDidLayoutSubviews() {
        guard !topLayer, let fitted else { return }
        // Re-entry from `settleInitialFit`'s synchronous `layoutIfNeeded` loses nothing: the loop samples every pass and rechecks final inputs.
        if settlingInitialFit { return }
        if steppingFit {
            sawLayoutDuringStep = true
            return
        }
        SafeAreaSteps.react(self) { [weak self] in
            guard let self, !self.topLayer, let fitted = self.fitted else { return }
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

    func refreshFittedSheet() {
        guard !topLayer, fitted != nil else { return }
        SafeAreaSteps.react(self) { [weak self] in
            guard let self, !self.topLayer, let fitted = self.fitted else { return }
            if !fitted.hasAccepted {
                self.settleInitialFit()
                return
            }
            self.stepOrRefreshFit(fromLayout: false, selectionChanged: false)
        }
    }

    func selectedDetentChangedForFit() {
        guard !topLayer, let fitted, fitted.hasAccepted else { return }
        SafeAreaSteps.react(self) { [weak self] in
            guard let self, !self.topLayer, let fitted = self.fitted, fitted.hasAccepted else { return }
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

    private func stepOrRefreshFit(fromLayout: Bool, selectionChanged: Bool) {
        guard !topLayer, let fitted, fitted.hasAccepted, !settlingInitialFit, !steppingFit,
              let sheet = presentedSheet, let dialog,
              let host, let presenter = host.presenter, let session = presenter.session,
              session.state != .destroyed else { return }
        // Track UIKit's owed layout sample as `ModalController.stepOrRefreshFit` does.
        if fromLayout {
            fitted.awaitingSample = false
        } else if fitted.awaitingSample {
            viewIfLoaded?.setNeedsLayout()
            return
        }
        guard !presenter.applying else { return }
        if FittedSheetTransaction.isServingMain {
            DispatchQueue.main.async { [weak self] in self?.refreshFittedSheet() }
            return
        }
        let width = availableWidth
        guard scroller.window != nil, width > 0 else { return }
        if waitingForMaximumRefresh && maximumDetentHeight == nil { return }
        let sheetMax = resolvedMaximumDetent(on: sheet)
        guard sheetMax > 0 else { return }
        if isMidDragOrTransition {
            if !fitted.running && selectionChanged && !isShowingFittedStop {
                fitted.wasShowingFitted = false
            }
            return
        }
        let availMax = max(0, sheetMax - barHeight)
        guard let inputs = makeFitInputs(dialog: dialog, sheetMax: sheetMax) else { return }
        fitted.extraAbove = barHeight
        let shownFitted = isShowingFittedStop
        let movedToFitted = !fitted.wasShowingFitted && shownFitted
        steppingFit = true
        sawLayoutDuringStep = false
        defer { steppingFit = false }
        if fitted.running {
            if inputs != fitted.acceptedInputs {
                let seedMoved = fitted.begin(inputs: inputs, maximum: availMax, below: 0)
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
            let seedMoved = fitted.begin(inputs: inputs, maximum: availMax, below: 0)
            if shownFitted && (seedMoved || (movedToFitted && !fromLayout)) {
                fitted.awaitingSample = true
                if seedMoved {
                    animateSheetChanges(on: sheet) { sheet.invalidateDetents() }
                }
                scheduleNextSampleIfLaidOut()
                return
            }
        }
        let outcome = fitted.step(
            runtime: session.runtime,
            view: dialog.id,
            maximum: availMax,
            below: 0,
            width: width,
            covers: dialogCovers(for: dialog),
            liveUpdate: sampleDialogOwnerUpdate(),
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
                self.reconcileAfterFit(on: sheet, dialog: dialog, sheetMax: sheetMax)
                if changed || sheet.selectedDetentIdentifier != prevSelected {
                    sheet.invalidateDetents()
                }
            }
            let nowFitted = isShowingFittedStop
            if !shownFitted && nowFitted {
                fitted.wasShowingFitted = true
                let nextMax = resolvedMaximumDetent(on: sheet)
                let nextAvail = max(0, (nextMax > 0 ? nextMax : sheetMax) - barHeight)
                let nextInputs = (nextMax > 0 ? makeFitInputs(dialog: dialog, sheetMax: nextMax) : nil) ?? inputs
                fitted.extraAbove = barHeight
                let seedMoved = fitted.begin(inputs: nextInputs, maximum: nextAvail, below: 0)
                fitted.awaitingSample = true
                if seedMoved {
                    animateSheetChanges(on: sheet) { sheet.invalidateDetents() }
                }
                scheduleNextSampleIfLaidOut()
                return
            }
            let latestMax = resolvedMaximumDetent(on: sheet)
            if latestMax > 0,
               let latestInputs = makeFitInputs(dialog: dialog, sheetMax: latestMax),
               latestInputs != fitted.acceptedInputs {
                fitted.wasShowingFitted = nowFitted
                let latestAvail = max(0, latestMax - barHeight)
                fitted.extraAbove = barHeight
                let seedMoved = fitted.begin(inputs: latestInputs, maximum: latestAvail, below: 0)
                fitted.awaitingSample = true
                if seedMoved && nowFitted {
                    animateSheetChanges(on: sheet) { sheet.invalidateDetents() }
                }
                scheduleNextSampleIfLaidOut()
                return
            }
            fitted.wasShowingFitted = nowFitted
            place()
            host.containingBlockChanged()
        }
    }

    func fittedPublication(block: HostBlock) -> FittedPublication? {
        if clearFittedOnPublish {
            rolledBackClearFitted = true
            clearFittedOnPublish = false
            return .publish(block: block, unsettled: false, adopt: false)
        }
        guard let fitted else { return nil }
        if !fitted.hasAccepted { return .waitFirst }
        if fitted.running { return .holdLast }
        let publish = fitted.takePendingPublish()
        let presented = navigationController ?? self
        let atFitted = isShowingFittedStop && !isMidDrag && !presented.isBeingDismissed
        let maxH = fitted.basis > 0 ? fitted.basis : (availableHeight ?? 0)
        let hostBlock: HostBlock = atFitted
            ? HostBlock(width: .size(availableWidth), height: .atMost(maxH))
            : block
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

extension DialogSheets {
    func refreshFittedSheets() {
        for entry in entries where !entry.closing {
            if entry.controller.topLayer {
                entry.controller.place()
            } else {
                entry.controller.refreshFittedSheet()
            }
        }
    }

    func fittedPublication(for dialogID: UInt32, block: HostBlock) -> FittedPublication? {
        guard let entry = entries.first(where: { $0.dialog.id == dialogID && !$0.closing }) else { return nil }
        return entry.controller.fittedPublication(block: block)
    }

    func rollbackFittedPublications() {
        for entry in entries { entry.controller.rollbackFittedPublication() }
    }

    func commitFittedPublications() {
        for entry in entries { entry.controller.commitFittedPublication() }
    }

    func takeClearedFitUnsettled() -> [UInt32] {
        guard !pendingUnsettledClears.isEmpty else { return [] }
        let activeFitted = Set(entries.compactMap { !$0.closing && $0.controller.fitted != nil ? $0.dialog.id : nil })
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
