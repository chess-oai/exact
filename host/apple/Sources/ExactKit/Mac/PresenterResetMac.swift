// Document teardown for AppKit `Presenter` restarts (`ExactSession.boot` / `destroy`).
// Clears every per-document view, per-node map, timer, and child host so a new runner
// numbering nodes from 1 never inherits state from the retired document.
#if os(macOS)
import AppKit

extension Presenter {
    /// A restart: every view and per-document table goes; only session/window-owned state survives.
    func reset() {
        whileResetting {
            // Clear any pre-reset deferred geometry before chrome teardown (`toolbar.reset`) can defer
            // a window resize for the incoming boot batch (`testResetDoesNotApplyGeometryAheadOfTheIncomingBootBatch`).
            pendingGeometry = nil
            MainActor.assumeIsolated { HeldState.retire(self) } // before its views leave the map (HeldState.swift)
            WakeLockLink.hold?(self, false); releaseOrientationLock()
            routeInspectors = [:]
            rootTabs = [:] // the new host's first batch says them again
            cancelPageElementScroll(viewport.contentView)
            pageElementAnimation = nil
            resetFragments()
            focusEvents.reset(); TipLink.installed?.withdraw(owner: self)

            hoverMoves.removeAll()
            hoverLink?.invalidate(); hoverLink = nil
            followLink?.invalidate(); followLink = nil
            scrollRestFollow?.cancel(); scrollRestFollow = nil
            followWake.cancel()
            restScheduler.cancel()
            pointerHeld = nil; pointerPath = []; pointerSource = nil; pointerDrag = nil
            mouseChain.clearPointerDown()
            trackedPointerEvent = nil; trackedCanvas = nil
            agentPointerWindow = nil; pointerWindow = nil
            pointerOverText = false
            svgCursorName = nil
            if let previous = dynamicCursor {
                dynamicCursor = nil
                if NSCursor.current === previous { NSCursor.arrow.set() }
            }
            keyCommand = nil; pressSplitRow = nil; lastWheel = nil; composedChord = nil
            pressClick = nil; nativeClick = nil; pressWindowPoint = nil; pressGivenInput = nil; pressHeld = ""
            defaultPrevented = false; propagationStopped = false
            mouseChain.bubbledPress?.cancel()
            mouseChain.early = nil; mouseChain.earlyArea = nil; mouseChain.reported = []; mouseChain.heldUp = nil; mouseChain.releaseAfterBubbling = false

            elements.reset()
            flightHost.reset()
            viewport.invalidateDocumentFit()
            session?.regions.reset()
            session?.rasters?.reset()
            session?.text.readerParagraphs.removeAll()
            mouseSwipe.cancel()
            mouseLayoutPan.abandon()
            mouseDrags.height.cancel()
            mouseDrags.transform.cancel()
            reorders.mouse.cancel()
            reorders.abandon()
            collections.reset()
            dataTables.reset()
            tables.reset()
            leaves?.reset()
            autofocusProcessed.removeAll()
            menus.reset()
            dialogs.reset()
            (viewport.contentView as? DropClipView)?.registeredTypes = []
            sidebar.syncDragTypes([])
            dragDestinations = false
            registeredDragTypes = []
            planDragTypes = nil
            loggedDropRuleProps.removeAll()
            dragIndex.reset()
            decoratedNodeCount = 0; accentNodeCount = 0; symbolNodeCount = 0
            SpringLoadMac.reset(of: self)
            toolbar.reset() // its header's cover goes with `covers.reset()` below, untold
            navigation.reset()
            inputGates.reset()
            sidebar.reset()
            statusItems.reset()
            blocks.reset()
            ownerTerms.reset()
            titleBarRegions.reset()
            shortcuts.reset()
            covers.reset()
            segments.reset()
            controls.reset()
            fieldSelections.reset()
            edited = nil
            session?.canvases.reset()
            teardown.finish()

            for id in Array(leaving.keys) { _ = endExit(id) }
            views.values.forEach { $0.forget() }
            root.subviews.forEach { $0.removeFromSuperview() }
            views.removeAll(); inlineOwners.removeAll(); listViews.removeAll()
            ScrollportBars.reset(in: self)
            stickies.reset(); fixedOverlay.reset(); tableGrid.reset(); svgFocus.reset(); svg?.reset(); boxAnimations.reset(); boxFilters?.reset(); canvas2d.reset(); glassGroups.reset()
            popoverEvents.reset(); anchorChanges.reset()

            hoverTransition &+= 1; inlineHoverTransition &+= 1
            hoveredInline = nil
            hoveredSvg = []; hoveredSvgOwner = nil
            hoveredNodes = []; hovered = nil; lookHovered.removeAll()
            chrome = ChromeIndex()
            AriaCarriers.forget(presenter: self)
            scrollers.removeAll()
            subsystemTracked.removeAll()
            pendingScrolls.removeAll(); scrollFitOwed.removeAll(); snapOwed.removeAll(); oneAxisClips.removeAll()
            pendingTips.removeAll()
            regionsUntold.removeAll()
            regionMeasures = PositionArea.MeasureCache()
            gridMoved.removeAll()
            toldModal = nil; shownMenus.removeAll(); landing = VoiceOverLanding(); menusHeldFocus.removeAllObjects()
            tabStart = nil; keyViewBefore.removeAllObjects(); keyViewLoopStale = false; keyViewLoopMode = nil
            renewing.removeAll()
            hasRenewedLists = false
            drags.reset()
            videoVisibility?.reset()
            selection.reset()
            visibleText.removeAll(); textWorkOwed.removeAll(); textWorkNeedsScan = false; textNamespace = nil
            textViewportIndex = nil
            stopPump()
            listTravel.removeAll()
            listFillCosts.removeAll()
            textPending = false; dirtyCursorRects.removeAll()
            for (_, _, dropped) in waiting { dropped() }
            waiting.removeAll(); afterBatchWork.removeAll(); intrinsicSizes.removeAll()
        }
    }

    /// Fits any scroller whose frame or content changed during a batch once covers and reaches stand.
    func flushScrollFits() {
        guard !scrollFitOwed.isEmpty else { return }
        let ids = scrollFitOwed
        scrollFitOwed.removeAll(keepingCapacity: true)
        ScrollEnd.whileClamping {
            for id in ids { views[id]?.fitScroll() }
        }
    }
}
#endif
