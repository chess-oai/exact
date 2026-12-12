#if os(iOS) || os(tvOS)
import ExactCore
import UIKit

extension OwnerBlocks {
    private var canTakeSingleOwner: Bool {
        // Child route/search layouts do not change session-level bounds, safe areas, or policy
        // (`ExactView.fitSession` refreshes `toldSession` whenever those change); fall back to
        // full `publish()` whenever initial `toldSession`, dirty `ownerWrites`, or native targets
        // need full publication or registration. The unchanged fast paths share `tell()`'s
        // post-take tail via `syncAfterTake()`.
        guard viewChanges == 0, !resetting, !presenter.resetting, !presenter.applying,
              !isDeferringTell, !Owner.shared.isServingMain, let session = presenter.session,
              session.state != .destroyed, session.isIdle, !session.fillInFlight,
              awaiting.isEmpty, !revealOwed, !ownerWritesDirty, !hasBeforeTake else { return false }
        if !pending.isEmpty || (samplesOwners && toldSession == nil) { return false }
        #if os(iOS)
        if session.nativeTargets.count > 0 { return false }
        #endif
        return true
    }

    /// Re-sample a single primary route using the same sampler as `take(shown:)`.
    /// When the route's block, placement, side bars, owner update, and visibility claims
    /// match what was last told, return without sampling other owners or calling the runtime.
    package func publish(route: any RouteSurface) {
        guard canTakeSingleOwner,
              route.transitionCoordinator == nil,
              presenter.views[route.node.id] === route.node,
              let view = route.bootSurface ?? route.viewIfLoaded,
              view.window != nil,
              !NativeGeometry.animates(view.layer),
              let prevBlock = told[route.node.id],
              presenter.navigation.primaryStacks.contains(where: { $0.stackRoutes.contains { $0 === route } }) else {
            publish()
            return
        }
        let id = route.node.id
        let block = self.block(in: view)
        guard !block.isEmpty else { publish(); return }
        if ExactEnv.authoredChrome { route.fitContentViewport(in: block) }
        let entry: (block: HostBlock, placement: BlockPlacement?) = (.size(block.size), placement(of: route, block: block, in: view))
        guard prevBlock.block == entry.block, prevBlock.placement == entry.placement else {
            publish()
            return
        }
        #if os(iOS)
        guard toldSideBars[id] == sideBars(for: route, in: view) else { publish(); return }
        #endif
        if samplesOwners, !presenter.navigation.holdsOwnerSample(for: route) {
            guard let prevUpdate = toldUpdates[id] else { publish(); return }
            var unchanged = false
            SafeAreaSteps.stepping {
                unchanged = (sampleOwner(controller: route, view: view) == prevUpdate)
            }
            guard unchanged else { publish(); return }
        }
        guard toldShown == visibilityClaims(), stacksInPlace().changes.isEmpty else {
            publish()
            return
        }
        syncAfterTake()
    }

    /// Re-sample paired search results using the same sampler as `take(shown:)`.
    /// Returns early without sampling other owners when block, placement, update, and visibility
    /// claims all match what was last told.
    package func publishSearchResults() {
        guard canTakeSingleOwner,
              let session = presenter.session,
              let measured = presenter.navigation.measureSearchResults(),
              let owner = presenter.navigation.container, !measured.block.isEmpty,
              let prevBlock = told[measured.root.id],
              !NativeGeometry.animates(measured.view.layer) else {
            publish()
            return
        }
        let id = measured.root.id
        let entry = searchResultsEntry(for: measured, owner: owner)
        guard prevBlock.block == entry.block, prevBlock.placement == entry.placement else {
            publish()
            return
        }
        if samplesOwners {
            var unchanged = false
            SafeAreaSteps.stepping {
                if let sampled = sampleSearchResultsUpdate(session: session) {
                    guard sampled.id == id, let prevUpdate = toldUpdates[id] else { return }
                    unchanged = (sampled.update == prevUpdate)
                } else {
                    unchanged = (toldUpdates[id] == nil)
                }
            }
            guard unchanged else { publish(); return }
        }
        guard toldShown == visibilityClaims(), stacksInPlace().changes.isEmpty else {
            publish()
            return
        }
        syncAfterTake()
    }

    /// Current owner blocks, side-bar insets, bar items, placeholders, fitted-sheet metadata and owner updates
    /// gathered for `take(shown:)`.
    struct CollectedBlocks {
        var now: [UInt32: (block: HostBlock, placement: BlockPlacement?)] = [:]
        var sideBars: [UInt32: UIEdgeInsets] = [:]
        var barItems: Set<UInt32> = []
        var shownPlaceholders: Set<UInt32> = []
        var placeholderShows: [(UInt32, Bool)] = []
        var fitUnsettled: [(UInt32, Bool)] = []
        var fitAdopts: [(UInt32, Bool)] = []
        var sampled: [UInt32: OwnerUpdateIOS] = [:]
    }

    /// Collects every block source `take(shown:)` publishes (panes, bar items, dialog sheets,
    /// primary and presented routes, cancelled-swipe holds, search results, split placeholders,
    /// and arrangements), sampling each owner's update where the walk meets it.
    func collectBlocks() -> CollectedBlocks {
        var out = CollectedBlocks()
        let sample = { (id: UInt32, controller: UIViewController, view: UIView) in
            guard self.samplesOwners else { return }
            out.sampled[id] = self.sampleOwner(controller: controller, view: view)
        }
        for pane in presenter.navigation.paneBlocks { out.now[pane.id] = (pane.block, pane.placement) }
        for (id, block) in presenter.navigation.barItemBlocks {
            out.now[id] = (block, nil)
            out.barItems.insert(id)
        }
        for (id, block) in presenter.dialogs.containingBlocks {
            #if os(iOS)
            if samplesOwners,
               let fitted = presenter.dialogs.fittedPublication(for: id, block: block) {
                switch fitted {
                case .waitFirst, .holdLast:
                    if let held = told[id] { out.now[id] = held }
                    if let prev = toldUpdates[id] { out.sampled[id] = prev }
                    continue
                case .publish(let hostBlock, let unsettled, let adopt):
                    out.now[id] = (hostBlock, nil)
                    if let update = presenter.dialogs.ownerUpdate(for: id) { out.sampled[id] = update }
                    if let unsettled { out.fitUnsettled.append((id, unsettled)) }
                    if let adopt { out.fitAdopts.append((id, adopt)) }
                    continue
                }
            }
            #endif
            if samplesOwners, let update = presenter.dialogs.ownerUpdate(for: id) { out.sampled[id] = update }
            out.now[id] = (block, nil)
        }
        for (route, view, block, shown, presented) in routes() {
            let id = route.node.id
            let hostBlock: HostBlock
            #if os(iOS)
            hostBlock = (presented ? presenter.modals.popoverBlock(for: id, size: block.size) : nil) ?? .size(block.size)
            #else
            hostBlock = .size(block.size)
            #endif
            guard shown else {
                if let held = told[id] {
                    out.now[id] = held
                    if samplesOwners, let prev = toldUpdates[id] { out.sampled[id] = prev }
                } else if !block.isEmpty {
                    // A retained controller may rejoin below the top after
                    // leaving the stack. Its loaded bounds still own its
                    // content; no placement is claimed while it is offscreen.
                    out.now[id] = (hostBlock, nil)
                }
                continue
            }
            #if os(iOS)
            if presented, samplesOwners,
               let fitted = presenter.modals.fittedPublication(for: id, view: view, block: block) {
                switch fitted {
                case .waitFirst, .holdLast:
                    if let held = told[id] { out.now[id] = held }
                    if let prev = toldUpdates[id] { out.sampled[id] = prev }
                    continue
                case .publish(let hostBlock, let unsettled, let adopt):
                    out.now[id] = (hostBlock, nil)
                    if presenter.navigation.holdsOwnerSample(for: route) {
                        if let prev = toldUpdates[id] { out.sampled[id] = prev }
                    } else {
                        sample(id, route, view)
                    }
                    if let unsettled { out.fitUnsettled.append((id, unsettled)) }
                    if let adopt { out.fitAdopts.append((id, adopt)) }
                    continue
                }
            }
            if !presented, let insets = sideBars(for: route, in: view) { out.sideBars[id] = insets }
            #endif
            out.now[id] = (hostBlock, presented ? nil : placement(of: route, block: block, in: view))
            if samplesOwners, presenter.navigation.holdsOwnerSample(for: route) {
                if let prev = toldUpdates[id] { out.sampled[id] = prev }
            } else {
                sample(id, route, view)
            }
        }
        // A cancelled swipe's source leaves its stack for a moment before UIKit puts it back: while its view still shows
        // in a window, hold its last block, side bars and sampled update so it neither retracts its block nor reflows mid-cancel.
        for (id, route) in presenter.navigation.routeSurfaces where out.now[id] == nil && presenter.views[id] === route.node {
            guard let held = told[id], (route.bootSurface ?? route.viewIfLoaded)?.window != nil else { continue }
            out.now[id] = held
            #if os(iOS)
            if let sides = toldSideBars[id] { out.sideBars[id] = sides }
            #endif
            if samplesOwners, let prev = toldUpdates[id] { out.sampled[id] = prev }
        }
        if let results = presenter.navigation.measureSearchResults(), let owner = presenter.navigation.container, !results.block.isEmpty {
            out.now[results.root.id] = searchResultsEntry(for: results, owner: owner)
        }
        for placeholder in presenter.navigation.splitPlaceholders {
            let id = placeholder.root.id
            let block = self.block(in: placeholder.view)
            guard placeholder.shown, !block.isEmpty else { continue }
            out.shownPlaceholders.insert(id)
            let place: BlockPlacement? = presenter.navigation.container.flatMap { owner in
                guard owner.window != nil, owner.window === placeholder.view.window else { return nil }
                return BlockPlacement(rect: NativeGeometry.convert(block, from: placeholder.view, to: owner), within: owner.id)
            }
            out.now[id] = (.size(block.size), place)
            #if os(iOS)
            if let insets = sideBars(for: placeholder.controller, in: placeholder.view) { out.sideBars[id] = insets }
            #endif
            sample(id, placeholder.controller, placeholder.view)
            if !toldPlaceholders.contains(id) || placeholder.restyled || placeholder.root.style["display"]?.string == "none" {
                out.placeholderShows.append((id, true))
            }
        }
        for id in toldPlaceholders where !out.shownPlaceholders.contains(id) && presenter.views[id] != nil {
            out.placeholderShows.append((id, false))
        }
        #if os(iOS)
        if #available(iOS 27.1, *) {
            let panes = samplesOwners ? presenter.arrangements.shownPanes : [:]
            for (id, pane) in presenter.arrangements.blocks {
                out.now[id] = pane
                if let holder = panes[id] { sample(id, holder, holder.view) }
                guard pane.placement?.rect.isEmpty == false, !ExactEnv.authoredChrome,
                      let tabs = presenter.navigation.tabController, let view = presenter.views[id]?.superview else { continue }
                let insets = tabs.barInsets(beside: view)
                if insets != .zero { out.sideBars[id] = insets }
            }
        }
        #endif
        return out
    }
}
#endif
