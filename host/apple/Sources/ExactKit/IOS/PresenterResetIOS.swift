// Document teardown for UIKit `Presenter` restarts (`ExactSession.boot` / `destroy`).
// Clears every per-document view, per-node map, timer, and child host so a new runner
// numbering nodes from 1 never inherits state from the retired document.
#if os(iOS) || os(tvOS)
import UIKit

extension Presenter {
    /// A restart: every view and per-document table goes; only session/window-owned state survives.
    func reset() {
        whileResetting {
            if let v = viewport as? Viewport {
                v.authoredBars = [:]
                v.edgeBars.values.forEach { $0.value.map(ControlBars.detach) }
                v.edgeBars = [:]
                v.edgesOwed = false
                v.documentNode = nil
                v.scrollportBars = []
                v.childLists = [:]
                if v.writtenWhole { ScrollInsetsIOS.release(v) }
            }
            listRowDependencies = nil
            nativeControlMenusOwed = false
            resetFragments()
            MainActor.assumeIsolated { HeldState.retire(self) } // before its views leave the map (HeldState.swift)
            WakeLockLink.hold?(self, false) // the new host's first batch says it again
            rootTabs = [:] // the new host's first batch says them again
            releaseOrientationLock()
            focusByKeyboard = false
            focusEvents.reset(); TipLink.installed?.withdraw(owner: self)
            // Every hatched node ends first, its view and platform object there.
            elements.reset(); deferredPresses.reset()
            flightHost.reset(); canvasKey = nil
            session?.transformInputHold?.cancel()
            reorders.abandon()
            session?.rasters?.reset()
            collections.reset(); elementScrolls.cancelAll()
            autofocusProcessed.removeAll()
            segments.reset()
            accent.release()
            groupedLists?.reset()
            controls.reset()
            fieldSelections.reset()
            edited = nil
            menus.reset()
            #if os(iOS)
            dragOut?.reset()
            dragIn?.reset()
            textSelection.reset()
            carriedFocus = nil
            statusBarNoted.removeAll()
            #endif
            #if os(tvOS)
            focusKey = nil
            #endif
            swipeActions.reset(); rowCells.reset()
            pool.reset()
            SymbolRasterCache.shared.clear()
            leaves?.reset()
            flats.reset()
            keyboardToolbars.reset()
            pinnedRoom.release()
            #if os(iOS)
            if #available(iOS 27.1, *) { (arrangementHost as? ArrangementHost)?.reset() }
            #endif
            owners.reset {
                modals.reset()
                navigation.reset(); navigation.rebooting()
            }
            session?.canvases.reset()

            for id in Array(leaving.keys) { _ = endExit(id) }
            views.values.forEach { $0.forget() }
            root.subviews.forEach { $0.removeFromSuperview() }
            chrome = ChromeIndex(); documentRoot = nil; revealOwed = false
            AriaCarriers.forget(presenter: self)
            views.removeAll(); inlineOwners.removeAll(); listViews.removeAll()
            stickies.reset(); fixedOverlay.reset(); tableGrid.reset(); svgFocus.reset(); svg?.reset(); boxAnimations.reset(); boxFilters?.reset(); canvas2d.reset(); glassGroups.reset()
            popoverEvents.reset(); anchorChanges.reset()

            scrollers.removeAll(); pendingScrolls.removeAll(); scrollFitOwed.removeAll(); scrollPortOwed.removeAll(); leftBeforeFrame.removeAll(); snapOwed.removeAll(); materialNodes.removeAll(); oneAxisClips.removeAll(); contextNodes.removeAll(); contextAnchors.removeAll()
            for entry in awaitingFrame { entry.view?.awaitingShown = false }
            geometryApplied.removeAll(); placedAnew.removeAll(); gridMoved.removeAll(); awaitingFrame.removeAll()
            offWindowTextRasters.removeAll(); windowMoveNoted = 0; hasHeldElementScrolls = false
            decoratedNodeCount = 0; highlightAccentCount = 0; extensionsRefreshPending = false; pendingFlowDecorationRoots.removeAll()
            announcedModal = nil; modalViews.removeAllObjects()
            fieldsWaiting.removeAll(); regionsUntold.removeAll(); regionMeasures = PositionArea.MeasureCache()
            hoverTransition &+= 1; inlineHoverTransition &+= 1
            clearHoverTracking()
            hoveredInline = nil; hovered = nil; hoveredNodes = []; hoveredSvg = []; hoveredSvgOwner = nil; hoverTrack = HoverTrack(); editing = nil; inputStarted = nil
            cancelPendingFocus(); focusAsked = nil; autofocusedThisTurn = nil; pressHandoff = nil; svgFontsText = nil
            defaultPrevented = false; propagationStopped = false; pressHeld = ""; pressPoint = nil; pressInput = nil
            scrollPump.reset(); textIndex.reset(); textClips = nil; textRasters.dropKept()
            textViews.removeAll(); owedText.removeAll(); textNamespace = nil; movingText.removeAll(); inlineMenuTexts.removeAll(); presentedText.removeAll(); changedText.removeAll()
            drags.reset(); nativeGeometry.reset()
            videoVisibility?.reset()
            fixedGradients.removeAllObjects()
            intersectNodes.removeAllObjects()
            ScrollMembership.epoch &+= 1
            pageGeometryOwed = false; projectionSyncOwed = false
            for (_, _, dropped) in waiting { dropped() }
            waiting.removeAll()
            intrinsicSizes.removeAll()
        }
    }

    /// Fast path for 120 Hz pure-`.present` motion ticks: skips collection,
    /// control, menu, accessibility, navigation, and full-tree sync passes.
    /// Two passes stay, for what a tick can change: the flat leaves' flush
    /// (a layout transition puts a clipping box's children in a clip box, and
    /// its leaves follow them) and the glass pass (an opacity or that
    /// transition's mask on a grouped glass's path, LLP 1053.000.000 D4).
    func applyPresentOnly(_ batch: Batch, languageChanged: Bool) -> Bool {
        guard !applying, !languageChanged, !batch.ops.isEmpty,
              !batch.replacesTree, batch.rides.isEmpty,
              !batch.splitChanged, batch.routeInspectors == nil,
              batch.rootTabs == nil, batch.segmentGroups == nil,
              batch.controlReads?.isEmpty != false, !batch.controls,
              batch.error == nil, batch.wakelock == nil, batch.orientation == nil,
              !batch.layoutProvisional, batch.input == nil,
              // Test the batch's own terms first: `syncOwed` asks UIKit for transition coordinators
              batch.ops.allSatisfy({ $0.op == .present }),
              !pageGeometryOwed, !navigation.syncOwed,
              !Presenter.animationMayBeOpen else { return false }
        for op in batch.ops where flats.isFlat(op.id) && op.property != "opacity" { return false }
        let post = Self.signpostLog.signpostsEnabled ? Self.signposts.beginInterval("apply") : nil
        let phase = HostPhases.shared.begin(.apply)
        defer {
            if let post { Self.signposts.endInterval("apply", post) }
            HostPhases.shared.end(phase)
        }
        collections.invalidatePresent(batch)
        anchorChanges.reset()
        svg?.seek(clock: session?.clock); boxAnimations.seek(clock: session?.clock)
        if !NodeView.extensionMirrors { NodeView.extensionsLookAgain() }
        applying = true
        var spatial = false
        for op in batch.ops {
            let id = op.id
            if flats.isFlat(id) {
                if let boxFilters, !boxFilters.isEmpty, let host = flats.host(of: id) { boxFilters.touched(host) }
                flats.opacity(id, Float(op.x))
                continue
            }
            guard let v = views[id] ?? leaving[id]?.view else { continue }
            if let boxFilters, !boxFilters.isEmpty { boxFilters.touched(v) }
            if let c = v.paragraphOwner.canvasAbove { c.needsCapture = true }
            anchorChanges.notePresentation(op, on: v)
            let x = CGFloat(op.x)
            switch op.property {
            case "translate": v.translatePx = CGPoint(x: x, y: CGFloat(op.y)); v.translatePercent = CGPoint(x: CGFloat(op.w), y: CGFloat(op.h)); v.applyTransform(); spatial = true
            case "layout": v.layoutOffset = CGPoint(x: x, y: CGFloat(op.y)); v.layoutResize = CGSize(width: CGFloat(op.w), height: CGFloat(op.h)); v.applyTransform(); v.applySurface(); spatial = true
            case "scale": v.scale = CGPoint(x: x, y: CGFloat(op.y)); v.applyTransform(); spatial = true
            case "rotate": v.rotate = x; v.rotationAxis = [op.y, op.w, op.h]; v.applyTransform(); spatial = true
            case "opacity": let alpha = v.alpha; v.presentOpacity(x); navigation.presentOpacity(v, alphaBefore: alpha)
            case "flight": flightHost.present(id, x); spatial = true
            default: break
            }
        }
        flats.flush()
        if spatial { fitDocument() }
        if !flightHost.isEmpty { flightHost.batchApplied() }
        glassGroups.reconcile()
        if !contextNodes.isEmpty { positionContexts() }
        if owners.needsScrollerWrite { owners.writeScrollers() }
        settleScrollPorts()
        applying = false
        if spatial, !fixedGradients.allObjects.isEmpty { reaimFixedGradients() }
        if let boxFilters, !boxFilters.isEmpty { boxFilters.render() }
        if spatial { videoVisibility?.changed() }
        if !chrome.ids("accessibilityModal").isEmpty { syncModal() }
        if !waiting.isEmpty {
            let q = waiting
            waiting = []
            for (id, f, dropped) in q { if id.map({ textHost($0) != nil }) ?? true { f() } else { dropped() } }
        }
        reconcileTextNamespace()
        if spatial || !owedText.isEmpty { scrollPump.batchApplied(moved: spatial) }
        #if os(iOS)
        if spatial { textSelection.batchEnded() }
        #endif
        if spatial { scheduleHoverReconcile() }
        return true
    }

    /// Settles each scroller's port and clip a pass moved (`NodeView.scrollPortChanged`), a batch's or a present-only
    /// one's, on the frames its writers left.
    func settleScrollPorts() {
        guard !scrollPortOwed.isEmpty else { return }
        let ids = scrollPortOwed
        scrollPortOwed.removeAll(keepingCapacity: true)
        for id in ids { views[id]?.syncScrollCorner(settling: true) }
    }

    /// Settles the batch's ports (`settleScrollPorts`), then fits each plain scroll view whose frame or content changed
    /// in the batch once all frames, content extents, and reaches stand, so `fitScroll` never sees torn geometry
    /// mid-batch.
    func flushScrollFits() {
        // Drops the places still kept, so each lasts until its scroller's next fit or the end of the next pass. One
        // whose fit has not come leaves UIKit's clamp
        defer { leftBeforeFrame.removeAll(keepingCapacity: true) }
        settleScrollPorts()
        guard !scrollFitOwed.isEmpty else { return }
        let ids = scrollFitOwed
        scrollFitOwed.removeAll(keepingCapacity: true)
        ScrollEnd.whileClamping {
            for id in ids { views[id]?.fitScroll() }
        }
    }
}
#endif
