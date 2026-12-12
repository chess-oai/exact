// Coalesced UIKit window-move handling and cached tint metadata for `NodeView`
// (`#3288`): avoids O(N^2) subtree raster walks, per-node async text-drop
// allocations, lazy host materialization, and redundant tint/style passes when
// UIKit reparents an entire route during navigation transitions.
#if os(iOS) || os(tvOS)
import UIKit

extension NodeView {
    /// Cached `text_decoration_line` presence bit maintained by `style.didSet`.
    var hasDecorationLine: Bool { (tintFlags & 0b10000) != 0 }

    /// Cached check for whether `style` or `inlineText` references `@tint`.
    /// Bits: 0=styleChecked, 1=styleNamesTint, 2=inlineChecked, 3=inlineNamesTint.
    var usesTint: Bool {
        if (tintFlags & 0b0001) == 0 {
            let names = !style.isEmpty && style.values.contains(where: \.namesTint)
            tintFlags = (tintFlags & ~0b0010) | 0b0001 | (names ? 0b0010 : 0)
        }
        if (tintFlags & 0b0010) != 0 { return true }
        if (tintFlags & 0b0100) == 0 {
            let names = !inlineText.isEmpty && inlineText.contains(where: \.namesTint)
            tintFlags = (tintFlags & ~0b1000) | 0b0100 | (names ? 0b1000 : 0)
        }
        return (tintFlags & 0b1000) != 0
    }

    /// Per-node window-move handler invoked from `NodeView.didMoveToWindow()`.
    /// Presenter-wide notifications coalesce once per turn, and raster updates
    /// act on `self` alone because UIKit calls `didMoveToWindow()` on every
    /// descendant in a moved subtree.
    func handleWindowMove() {
        guard let presenter else {
            if window == nil {
                pressEpoch &+= 1
                handOffPointerContacts()
                releasePointerPresses()
                if pressContact?.routesBubbledPress == true { cancelPressContact() }
                if textRaster != nil { DispatchQueue.main.async { [weak self] in self?.dropTextRasterOffWindow() } }
            }
            if extras?.transformRecognizer != nil || extras?.transformContact != nil { hostTransformGestures() }
            return
        }
        let inWindow = window != nil
        if isParagraph {
            if !presenter.movingText.isEmpty { presenter.movingText.remove(id) }
            presenter.noteOwedText(self)
            if inWindow && !textRasterSettled && usesTextRaster { presenter.scrollPump.noteTextMovedIntoWindow() }
        }
        if presenter.menusLoaded { presenter.menus.kept.syncOwed = true }
        if !inWindow {
            pressEpoch &+= 1
            handOffPointerContacts()
            releasePointerPresses()
            // Focused by its autofocus and moved out of the window in the same
            // turn, which resigned it: a sheet's route going into the controller
            // UIKit presents, a grouped list's row into its cell. Its autofocus
            // runs again where it lands, as a hand-built form's field made first
            // responder on present keeps the keyboard.
            if presenter.autofocusedThisTurn === self {
                presenter.autofocusedThisTurn = nil
                presenter.autofocusProcessed.remove(ObjectIdentifier(self))
            }
            if pressContact?.routesBubbledPress == true { cancelPressContact() }
            if textRaster != nil { presenter.queueOffWindowTextRasterDrop(self) }
        }
        #if os(iOS)
        ControlBars.moved(self)
        #endif
        if presenter.transformGeometryLoaded || presenter.dragsLoaded {
            presenter.transformGeometry.changed()
        }
        if extras?.transformRecognizer != nil || extras?.transformContact != nil {
            hostTransformGestures()
        }
        presenter.noteWindowMove(inWindow: inWindow)
        presenter.unshown(self)
        if inWindow {
            if isParagraph && !textRasterSettled && usesTextRaster, (presenter.windowMoveNoted & 0b1000) == 0 {
                presenter.windowMoveNoted |= 0b1000
                presenter.requestTextPublication()
            }
            if hasRasterInterest || kind == "image" || kind == "list" || kind == "scroll" {
                presenter.session?.rasters?.viewMovedToWindow(self)
            }
            if let pending = presenter.pendingFocusNode, pending === self || pending.headerField?.window != nil {
                presenter.flushPendingFocus()
            }
            if presenter.hasHeldElementScrolls, presenter.elementScrolls.holds(self) {
                presenter.elementScrolls.flush()
            }
            if let hold = presenter.fragmentHeld, hold.target === self || hold.route === self {
                presenter.flushFragment()
            }
            materializeJoiningGlass()
            if symbolLayer != nil { refreshSymbolLayer() }
            if isParagraph, cachedTextSpecKey != nil { refreshTextForAppearance() }
            if !presenter.applying, presenter.collectionsLoaded, scrollView?.bounds.isEmpty == false,
               presenter.collections.snapshot(id)?.atEnd == true {
                presenter.collections.changed(id, user: false)
                presenter.collections.flushIfNeeded()
            }
        }
    }
}

extension Presenter {
    /// Coalesces presenter-wide async notifications (`videoVisibility`, animated
    /// image poke, and off-screen raster room checks) across all `NodeView`s in
    /// the same UIKit window-move turn.
    func noteWindowMove(inWindow: Bool) {
        let hadAny = windowMoveNoted != 0
        if (windowMoveNoted & 0b001) == 0 {
            windowMoveNoted |= 0b001
            videoVisibility?.changed()
        }
        if !inWindow, (windowMoveNoted & 0b010) == 0 {
            windowMoveNoted |= 0b010
            session?.rasters?.leftScreen()
        }
        if !hadAny {
            scheduleWindowMoveReset()
        }
    }

    /// Batches off-window text raster drops onto a single main-queue turn so
    /// detaching a route with hundreds of rasterized paragraphs does not spawn
    /// one `DispatchQueue.main.async` work item per paragraph.
    func queueOffWindowTextRasterDrop(_ node: NodeView) {
        let hadAny = windowMoveNoted != 0
        offWindowTextRasters.append(WeakNodeView(view: node))
        if (windowMoveNoted & 0b100) == 0 {
            windowMoveNoted |= 0b100
        }
        if !hadAny {
            scheduleWindowMoveReset()
        }
    }

    private func scheduleWindowMoveReset() {
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            let dropped = offWindowTextRasters
            offWindowTextRasters.removeAll(keepingCapacity: false)
            windowMoveNoted = 0
            for entry in dropped {
                entry.view?.dropTextRasterOffWindow()
            }
        }
    }
}
#endif
