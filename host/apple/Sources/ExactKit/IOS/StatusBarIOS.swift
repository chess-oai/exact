// The status bar's style, declared from state (LLP 1105): `status-bar-style`
// on any node; the declaration painted on top of what covers the bar wins.
// `system-bars-hidden` resolves by the same rule, separately.
// tvOS has no status bar.
#if os(iOS)
import UIKit

/// What the bar shows (D1, D4) and how a change reaches it, with the node
/// that decided it (the agent's `layout`, D7); and whether the status bar
/// and the home indicator give way, from the node that decided that.
package struct StatusBarChoice: Equatable {
    package var style: UIStatusBarStyle = .default
    var fade = false
    var source: UInt32?
    package var hidden = false
    var hiddenFade = false
    var hiddenSource: UInt32?
}

extension Presenter {
    /// Resolve the style once and, if it changed, have every controller
    /// UIKit may ask answer it in this turn (D5, D6). While a navigation or
    /// a presentation is moving, the last committed style stays; its end
    /// resolves again.
    /// `settled`: a transition's own end, whose coordinator may still be
    /// installed (a sheet's); only a push or pop that navigation starts next
    /// holds the style.
    package func resolveStatusBar(settled: Bool = false) {
        let (choice, invalid) = evaluateStatusBar()
        // Compare first: most batches change no style and note nothing new, and `transitioning` asks UIKit for coordinators.
        guard choice != statusBar || !invalid.isEmpty else { return }
        guard !(settled ? navigation.changing : navigation.transitioning), !modals.inTransition else { return }
        for (node, attribute, value) in invalid { noteStatusBarValue(node, attribute, value) }
        guard choice != statusBar else { return }
        HostLog.note(session, {
            let style = choice.style == .lightContent ? "light content" : choice.style == .darkContent ? "dark content" : "default"
            let scheme = session?.view?.traitCollection.userInterfaceStyle == .dark ? "dark" : "light"
            let hidden = choice.hidden ? ", system bars hidden (from #\(choice.hiddenSource ?? 0))" : ""
            return "appearance: status bar \(style)\(choice.source.map { " (from #\($0))" } ?? " (no declaration)")\(hidden), under a \(scheme) interface style"
        }())
        let animation = ExactEnv.agentFreezes ? (fadeStyle: false, hiding: UIStatusBarAnimation.none) : Self.statusBarAnimation(from: statusBar, to: choice)
        statusBar = choice
        statusBarUpdateAnimation = animation.hiding
        let apply = { [self] in
            onStatusBar?(choice)
            modals.statusBarChanged()
        }
        // `none` is no animation, even inside one already running (a keyboard's).
        if animation.fadeStyle || animation.hiding == .fade { UIView.animate(withDuration: 0.3, animations: apply) } else { UIView.performWithoutAnimation(apply) }
    }

    /// How an update from `old` to `new` animates. A style change fades when
    /// the style's winner says `fade` (D5). Hiding or showing takes the
    /// winning `system-bars-hidden` declaration's `status-bar-animation`, or,
    /// when none wins any more, the outgoing one's. That is the controllers'
    /// `preferredStatusBarUpdateAnimation`, which UIKit applies only to a
    /// change of `prefersStatusBarHidden`, so a style's fade block that
    /// carries a hide does not fade it. When the bar hides or shows in the
    /// same update, a style change is not seen apart from it.
    static func statusBarAnimation(from old: StatusBarChoice, to new: StatusBarChoice) -> (fadeStyle: Bool, hiding: UIStatusBarAnimation) {
        let fadeStyle = new.style != old.style && new.fade
        guard new.hidden != old.hidden else { return (fadeStyle, UIStatusBarAnimation.none) }
        return (fadeStyle, (new.hiddenSource != nil ? new.hiddenFade : old.hiddenFade) ? .fade : .none)
    }

    /// The style and the hiding the winners in scope declare (D2, D3).
    func statusBarChoice() -> StatusBarChoice { evaluateStatusBar().choice }

    private func evaluateStatusBar() -> (choice: StatusBarChoice, invalid: [(NodeView, String, String)]) {
        var choice = StatusBarChoice()
        var invalid: [(NodeView, String, String)] = []
        if let winner = statusBarWinner("statusBarStyle", "status-bar-style", ["light-content", "dark-content", "auto"], invalid: &invalid) {
            choice.style = switch winner.props["statusBarStyle"] {
            case "light-content": .lightContent
            case "dark-content": .darkContent
            default: Self.schemeStatusBar(winner)
            }
            choice.fade = winner.props["statusBarAnimation"] == "fade"
            choice.source = winner.id
        }
        if let winner = statusBarWinner("systemBarsHidden", "system-bars-hidden", ["true", "false"], invalid: &invalid) {
            choice.hidden = winner.props["systemBarsHidden"] == "true"
            choice.hiddenFade = winner.props["statusBarAnimation"] == "fade"
            choice.hiddenSource = winner.id
        }
        return (choice, invalid)
    }

    /// Of the nodes declaring `key` in scope that show, the one painted on top (D2, D3).
    /// Collects un-noted invalid values into `invalid` without mutating logs so a transition defers them.
    private func statusBarWinner(_ key: String, _ attribute: String, _ values: Set<String>,
                                 invalid: inout [(NodeView, String, String)]) -> NodeView? {
        let declared = carrying(key)
        guard !declared.isEmpty else { return nil }
        let scope = modals.statusBarScope
        // A node shown in a context menu's preview is UIKit's, not the screen's:
        // the scope is the session's view, the route presentations and the
        // popovers lifted over a dialog's sheet, as over the page. The sheet
        // leaves the bar to the screen under it.
        let roots = [session?.view].compactMap { $0 } + modals.surfaces(includingRetiring: false).map(\.view) + menus.sheetLayers
        let lifted = Set(navigation.routeSurfaces.values.compactMap { $0.lifted.map(ObjectIdentifier.init) })
        func shows(_ node: NodeView) -> Bool {
            // `visibility` is inherited and a child may show again: the node's own.
            guard node.window != nil, !node.cssVisibilityHidden else { return false }
            if session?.view != nil, !roots.contains(where: { node.isDescendant(of: $0) }) { return false }
            var up: UIView? = node
            while let u = up {
                if let n = u as? NodeView {
                    // A header the navigation bar shows in its place counts there.
                    if n.isHidden, !lifted.contains(ObjectIdentifier(n)) { return false }
                } else if u.isHidden { return false }
                up = u.superview
            }
            return true
        }
        let inScope: (NodeView) -> Bool = { node in
            if let covering = scope.covering { return node.isDescendant(of: covering) }
            return !scope.presented.contains { node.isDescendant(of: $0) }
        }
        func recordInvalid(_ node: NodeView, _ attribute: String, _ value: String) {
            guard !statusBarNoted.contains("\(node.id)|\(attribute)|\(value)") else { return }
            invalid.append((node, attribute, value))
        }
        let candidates = declared.filter { node in
            let value = node.props[key] ?? ""
            guard values.contains(value) else {
                recordInvalid(node, attribute, value)
                return false
            }
            if let a = node.props["statusBarAnimation"], a != "none", a != "fade" { recordInvalid(node, "status-bar-animation", a) }
            return inScope(node) && shows(node)
        }
        guard var winner = candidates.first else { return nil }
        for next in candidates.dropFirst() where Self.paintedAbove(next, winner) { winner = next }
        return winner
    }

    /// A bound value outside the set counts as unset (D1), said once per node and value.
    private func noteStatusBarValue(_ node: NodeView, _ attribute: String, _ value: String) {
        guard statusBarNoted.insert("\(node.id)|\(attribute)|\(value)").inserted else { return }
        session?.log("\(attribute)=\"\(value)\" on #\(node.id) is not one of its values; unset (LLP 1105 D1)")
    }

    /// Whether `a` paints over `b`: a descendant over its ancestor; between
    /// branches, at their nearest common ancestor, the higher `zPosition`,
    /// then the later subview, as Core Animation paints them.
    static func paintedAbove(_ a: UIView, _ b: UIView) -> Bool {
        if a.isDescendant(of: b) { return a !== b }
        if b.isDescendant(of: a) { return false }
        let chain = { (v: UIView) in sequence(first: v, next: \.superview).map { $0 } }
        let up = chain(b)
        for (child, parent) in zip(chain(a), chain(a).dropFirst()) {
            guard let i = up.firstIndex(where: { $0 === parent }), i > 0 else { continue }
            let other = up[i - 1]
            if child.layer.zPosition != other.layer.zPosition { return child.layer.zPosition > other.layer.zPosition }
            let subviews = parent.subviews
            return (subviews.firstIndex { $0 === child } ?? 0) > (subviews.firstIndex { $0 === other } ?? 0)
        }
        return false
    }

    /// `auto` (D4): the scheme a `color-scheme` subtree forces where the node
    /// sits, else the platform's default, which follows the system's.
    static func schemeStatusBar(_ node: UIView) -> UIStatusBarStyle {
        var up: UIView? = node
        while let v = up {
            if v.overrideUserInterfaceStyle != .unspecified { return v.overrideUserInterfaceStyle == .dark ? .lightContent : .darkContent }
            // Through a presented route's logical parents (LLP 1123 D2)
            up = (v as? NodeView)?.presenter?.eventParent(of: v) ?? v.superview
        }
        return .default
    }
}
#endif
