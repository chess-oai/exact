// LLP 1123 C11b: the route owns the items; its navigation controller owns their placement.
#if os(iOS)
import UIKit
import ExactKit

final class BottomToolbarItems: ProjectedBarItems {
    var rows: [NodeView] = []
    let faceTint = BarFaceTintView()
}

extension NavigationHost {
    /// The bottom toolbars `c` declares, whichever chrome draws them; its navigation controller's toolbar shows the first.
    func bottomRows(of c: RouteController) -> [NodeView] {
        let placed = presenter.chrome.ids("toolbarPlacement")
        return placed.isEmpty ? [] : c.node.childNodes.filter {
            placed.contains($0.id) && $0.props["toolbarPlacement"] == "bottom" && $0.props["accessibilityRole"] == "toolbar"
                && $0.style["display"]?.string != "none" && !$0.cssVisibilityHidden
        }
    }

    @discardableResult
    func projectBottomToolbar(_ c: RouteController, in nav: UINavigationController?) -> Bool {
        let rows = nav != nil && !ExactEnv.authoredChrome ? bottomRows(of: c) : []
        guard !rows.isEmpty || c.bottomToolbar != nil else { return false }
        let previous = c.liftedBottomRows
        let changed = !previous.elementsEqual(rows, by: ===)
        if changed {
            for old in previous where !rows.contains(where: { $0 === old }) && presenter.views[old.id] === old {
                old.isHidden = old.style["display"]?.string == "none"
            }
        }
        guard let row = rows.first else {
            let hadItems = c.toolbarItems?.isEmpty == false
            c.bottomToolbar?.faceTint.removeFromSuperview()
            c.bottomToolbar = nil
            c.setToolbarItems(nil, animated: false)
            if let nav { layoutToolbarBadges(in: nav) }
            presenter.controls.syncShown()
            return hadItems || changed
        }
        if rows.count > 1 {
            reportOnce("navigation: route \(c.key) has multiple bottom toolbars; UIKit shows the first row")
        }
        let store = c.bottomToolbar ?? BottomToolbarItems(c)
        c.bottomToolbar = store
        store.rows = rows
        if let nav {
            let owner = ownerStack(of: nav)
            store.faceTint.changed = { [weak self, weak presenter = livePresenter, weak store] in
                guard presenter != nil, let self, let store else { return }
                let route = store.controller as? RouteController
                if let current = route?.arriving ?? store.navigationController {
                    self.retintBarFaces(in: current)
                }
            }
            if let toolbar = owner.toolbar, store.faceTint.superview !== toolbar { toolbar.addSubview(store.faceTint) }
        }
        let needsHiding = rows.contains { !$0.isHidden }
        if needsHiding { for source in rows { source.isHidden = true } }
        if changed || needsHiding { presenter.controls.syncShown() }
        // A spacer with no props can be a flat leaf, absent from the view hierarchy.
        let children = presenter.flats.children(of: row.id) ?? row.childNodes.map(\.id)
        let shown = children.filter { id in
            guard let style = presenter.flats.leaves[id]?.style ?? presenter.views[id]?.style else { return false }
            return style["display"]?.string != "none" && !cssVisibilityHides(style)
        }
        let live = Set(shown)
        store.barPresses.removeAll(keepingCapacity: true)
        store.barItemsMade = store.barItemsMade.filter { live.contains($0.key) }
        store.barItemDimmed = store.barItemDimmed.filter { live.contains($0.key) }
        store.barSpaces = store.barSpaces.filter { live.contains($0.key) }
        #if EXACT_INSPECT
        store.itemNodes.removeAll(keepingCapacity: true)
        #endif
        let items = shown.map { id -> UIBarButtonItem in
            if let node = presenter.views[id], node.kind != "view" {
                return barItem(HeaderShape.Item(node), store)
            }
            let space = store.barSpaces[id] ?? UIBarButtonItem(systemItem: .flexibleSpace)
            store.barSpaces[id] = space
            return space
        }
        var wrote = false
        if !Self.same(c.toolbarItems, items) {
            c.setToolbarItems(items, animated: false)
            wrote = true
        }
        if let nav { layoutToolbarBadges(in: nav) }
        return wrote
    }

    func showBottomToolbar(_ nav: UINavigationController, for route: RouteController?, animated: Bool) {
        guard let stack = stacks[ObjectIdentifier(nav)] else { return }
        let shows = route?.bottomToolbar != nil
        guard shows || stack.showingRouteToolbar else { return }
        stack.showingRouteToolbar = shows
        if shows == nav.isToolbarHidden { nav.setToolbarHidden(!shows, animated: animated) }
        if let bottom = route?.bottomToolbar, let toolbar = ownerStack(of: nav).toolbar, bottom.faceTint.superview !== toolbar {
            toolbar.addSubview(bottom.faceTint)
        }
        retintBarFaces(in: ownerStack(of: nav), onlyIfChanged: true)
        layoutToolbarBadges(in: nav)
    }

    /// UIKit can put these controls beside the tab bar while its toolbar is detached.
    func bottomItem(_ id: UInt32) -> (UIBarButtonItem, UINavigationController)? {
        for route in controllers.values {
            guard let item = route.bottomToolbar?.barItemsMade[id]?.bar,
                  let nav = route.navigationController, nav.topViewController === route,
                  route.viewIfLoaded?.window != nil else { continue }
            let owner = split.flatMap { $0.nested && nav === $0.detail ? $0.list : nil } ?? nav
            if !owner.isToolbarHidden { return (item, owner) }
        }
        return nil
    }
}
#endif
