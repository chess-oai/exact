// @ref LLP 1069.001 (amended 2026-10-07) — an indeterminate `progress` is
// UIKit's activity indicator, centred in the node's box: `.medium`, or
// `.large` where the box's shorter side holds its 37 points; a `color` set
// on it its colour (an inherited one leaves UIKit's, LLP 1115 D4). It turns
// while it shows, and stops where it is hidden (`display: none` on it or
// above it), removed, or under the agent's clock, which shows one still frame. It is its own accessibility element (UIKit's
// "In progress"), named by the node's `aria-label`.
// @ref LLP 1116 D8 — with a `value`, it is UIKit's progress view instead
// (`.default`), across the content box at its own height, tinted by the
// node's `accent-color` (none leaves UIKit's tint), at HTML's fraction.
#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

extension ControlHost {
    /// The shorter side at which the large indicator replaces the medium
    /// one: the large one's own size.
    static let largeSide: CGFloat = 37
    /// UIKit's own indicator colour, which an unsaid `color` leaves.
    static let platformInk: UIColor = UIActivityIndicatorView(style: .medium).color

    func syncProgress() {
        let all = presenter.carrying(ControlKinds.progress).filter { $0.kind == "control" }
        let leaving = Set(presenter.leaving.values.flatMap { $0.members.map(\.id) })
        let held = ExactEnv.agentFreezes || presenter.session?.clock != nil
        syncBars(all.filter { $0.props["value"] != nil }, leaving: leaving, held: held)
        let owners = all.filter { $0.props["value"] == nil }
        let live = Set(owners.map(\.id))
        for id in Array(spinners.keys) where !live.contains(id) && !leaving.contains(id) {
            spinners.removeValue(forKey: id)?.removeFromSuperview()
        }
        for owner in owners {
            let spinner = spinners[owner.id] as? SpinnerIOS ?? {
                let made = SpinnerIOS(style: .medium)
                made.owner = owner
                // Stopped, it still shows its frame: the agent's still one.
                made.hidesWhenStopped = false
                made.isUserInteractionEnabled = false
                spinners[owner.id] = made
                return made
            }()
            let mount = owner.controlMount
            if spinner.superview !== mount { mount.addSubview(spinner) }
            let box = owner.contentBox()
            assign(spinner, \.style, min(box.width, box.height) >= Self.largeSide ? .large : .medium)
            if let readout = owner.barReadout, let stand = readout.superview as? HoldsBarReadout {
                // In a readout the bar hosts, what it leaves unsaid is the bar's (LLP 1141.004 D3): its own
                // `color`, else the nearest `accent-color` written on it or within the readout (`auto`
                // UIKit's), else UIKit's own colour. The accent is UIKit's tint at its share, as a `color`
                // that names the tint is: UIKit resolves it by the spinner's tint and greys it behind an
                // alert. That tint is the written accent where it is a colour, else the bar's, and it is the
                // spinner's own: the node views between it and the bar carry an accent from above the
                // readout, which does not reach it.
                let writer = owner.authoredLine.prefix { $0 !== readout }.first { $0.wrote("accent_color") }
                    ?? (readout.wrote("accent_color") ? readout : nil)
                spinner.ownTint = writer?.authoredAccentTint ?? stand.barTint
                assign(spinner, \.color, owner.ownUIColor("text_color") ?? writer?.accentUIColor() ?? Self.platformInk)
                place(spinner, of: owner, held: held, box: box)
                continue
            }
            // The spinner's own `color`, else an authored accent (on it or
            // around it, as the bar takes it: LLP 1121 D9), else UIKit's grey
            // (LLP 1115 D4: an inherited text colour is not the spinner's).
            let own = owner.ownUIColor("text_color")
            // An `accent-color` on it or above (not the platform's tint, which
            // `accent-color: AccentColor` names), else the design's AccentColor.
            let written = Self.authorsAccent(owner)
            // `accent-color: AccentColor` under an authored accent keeps that one, as the web's
            // `var(--exact-accent, AccentColor)` does (LLP 1121 D9, stage 9 F1).
            // (Resolved in the spinner's appearance, as the painters resolve it.)
            let above = written || owner.style["accent_color"]?.namesTint != true ? nil : authoredAbove(owner)
            // The spinner's own tint is the accent at or above that one (`ownAccent`), whose view its own need
            // not be beneath (a sheet's or a menu's logical parent), and its colour UIKit's tint at that
            // accent's share, which UIKit draws and dims. A theme's `AccentColor` is already on the root's
            // tint (`Presenter.applyThemeTint`), so it draws through UIKit's tint too and greys behind an alert.
            let kept = above.map { SystemColor.tint($0.style["accent_color"]?.tintAlpha ?? 1) }
            let theme = written || kept != nil ? nil : ThemeRoles.color("AccentColor", in: spinner)
            spinner.ownTint = above?.ownAccent ?? (theme != nil && owner.ownAccent != nil ? theme : nil)
            let accent = (written ? owner.accentUIColor() : nil) ?? kept ?? (theme != nil ? SystemColor.tint(1) : nil)
            assign(spinner, \.color, own ?? accent ?? Self.platformInk)
            place(spinner, of: owner, held: held, box: box)
        }
        // One leaving with its exit holds too, under the agent's clock.
        if held { for id in leaving { if let s = spinners[id], s.isAnimating { s.stopAnimating() } } }
    }

    /// Show, name, place and turn `spinner` for `owner`.
    private func place(_ spinner: UIActivityIndicatorView, of owner: NodeView, held: Bool, box: CGRect) {
        assign(spinner, \.isHidden, owner.cssVisibilityHidden)
        assign(spinner, \.accessibilityIdentifier, owner.props["testId"])
        // None restores UIKit's own ("In progress").
        assign(spinner, \.accessibilityLabel, owner.props["accessibilityLabel"])
        let natural = spinner.intrinsicContentSize
        assign(spinner, \.frame, CGRect(x: box.midX - natural.width / 2, y: box.midY - natural.height / 2,
                                        width: natural.width, height: natural.height))
        let turns = !held && !owner.cssVisibilityHidden && Self.shown(owner)
        if turns != spinner.isAnimating { if turns { spinner.startAnimating() } else { spinner.stopAnimating() } }
    }

    /// Whether `view` authors its `accent-color` (not the platform's tint,
    /// which `accent-color: AccentColor` names).
    static func authorsAccent(_ view: NodeView) -> Bool {
        guard let accent = view.style["accent_color"] else { return false }
        // A colour of its own, or one made from the tint (`Highlight`'s `@tint/0.2`); not the tint itself.
        if case .object(let o) = accent, let sys = o["sys"]?.string { return sys != "@tint" }
        return !accent.namesTint
    }
    /// The nearest view above `view` that authors an accent, if one does, by the authored tree
    /// (`Presenter.authoredParent`)
    func authoredAbove(_ view: NodeView) -> NodeView? {
        sequence(first: view as UIView, next: presenter.authoredParent).dropFirst().lazy.compactMap { $0 as? NodeView }.first(where: Self.authorsAccent)
    }

    /// The determinate bars (LLP 1116 D8). A change of value eases, as
    /// UIKit's does on a hand-built screen, except under the agent's clock,
    /// which shows where it lands; VoiceOver hears the percentage (or the
    /// node's `aria-valuetext`), as from UIKit's own.
    private func syncBars(_ owners: [NodeView], leaving: Set<UInt32>, held: Bool) {
        let live = Set(owners.map(\.id))
        for id in Array(bars.keys) where !live.contains(id) && !leaving.contains(id) {
            bars.removeValue(forKey: id)?.removeFromSuperview()
        }
        for owner in owners {
            let fresh = bars[owner.id] == nil
            let bar = bars[owner.id] ?? {
                let made = ProgressBarIOS(progressViewStyle: .default)
                made.owner = owner
                made.isUserInteractionEnabled = false
                bars[owner.id] = made
                return made
            }()
            let mount = owner.controlMount
            if bar.superview !== mount { mount.addSubview(bar) }
            let box = owner.contentBox()
            let height = bar.intrinsicContentSize.height
            assign(bar, \.frame, CGRect(x: box.minX, y: box.midY - height / 2, width: box.width, height: height))
            // UIKit draws the progress in the bar's tint and dims it; a share of it is the progress's colour
            assign(bar, \.progressTintColor, owner.accentShare)
            // Authored background-color colours the bar's track rather than painting the outer box (expo/exact#836).
            assign(bar, \.trackTintColor, owner.uiColor("background_color"))
            assign(bar, \.isHidden, owner.cssVisibilityHidden)
            assign(bar, \.accessibilityIdentifier, owner.props["testId"])
            assign(bar, \.accessibilityLabel, owner.props["accessibilityLabel"])
            let fraction = Float(ProgressSpec(owner.props).fraction)
            if bar.progress != fraction { bar.setProgress(fraction, animated: !fresh && !held && bar.window != nil) }
            let words = owner.props["accessibilityValueText"].flatMap { $0.isEmpty ? nil : $0 }
            assign(bar, \.accessibilityValue, words ?? NumberFormatter.localizedString(from: NSNumber(value: fraction), number: .percent))
        }
    }

    /// Whether nothing from the node up hides it: `display: none` hides a
    /// node's view, and a hidden ancestor hides it too.
    static func shown(_ view: UIView) -> Bool {
        var at: UIView? = view
        while let v = at {
            if v.isHidden { return false }
            at = v.superview
        }
        return true
    }

    /// The agent's `native.control` for a progress.
    func progressObservation(_ node: NodeView) -> [String: Any]? {
        if let bar = bars[node.id] {
            return ["view": "UIProgressView", "progress": Double(bar.progress), "tinted": node.channels("accent_color") != nil,
                    "size": [InspectionValue.r2(bar.bounds.width), InspectionValue.r2(bar.bounds.height)]]
        }
        guard let s = spinners[node.id] else { return nil }
        return ["view": "UIActivityIndicatorView", "style": s.style == .large ? "large" : "medium", "animating": s.isAnimating,
                "size": [InspectionValue.r2(s.bounds.width), InspectionValue.r2(s.bounds.height)]]
    }
}
/// UIKit's progress bar, which VoiceOver reads as an element of its own:
/// given the drag of a draggable node around it when asked (LLP 1094.000 D9).
final class ProgressBarIOS: UIProgressView {
    weak var owner: NodeView?
    #if os(iOS)
    override var accessibilityDragSourceDescriptors: [UIAccessibilityLocationDescriptor]? {
        get { super.accessibilityDragSourceDescriptors ?? owner?.presenter?.dragOut?.descriptors(of: self, isElement: true) }
        set { super.accessibilityDragSourceDescriptors = newValue }
    }
    // Its node's drop point ahead of UIKit's own (DragInLink.swift, LLP 1094.002 D3)
    override var accessibilityDropPointDescriptors: [UIAccessibilityLocationDescriptor]? {
        get { owner.flatMap { $0.presenter?.dragIn?.dropPoints(of: $0) } ?? super.accessibilityDropPointDescriptors }
        set { super.accessibilityDropPointDescriptors = newValue }
    }
    #endif
}

/// UIKit's activity indicator, given that drag as the bar is.
final class SpinnerIOS: UIActivityIndicatorView {
    weak var owner: NodeView?
    /// The tint given as the spinner's own, written when it changes. `tintColor` cannot say whether
    /// it holds one: with none it answers the tint the spinner inherits.
    var ownTint: UIColor? { didSet { if ownTint != oldValue { tintColor = ownTint } } }
    #if os(iOS)
    override var accessibilityDragSourceDescriptors: [UIAccessibilityLocationDescriptor]? {
        get { super.accessibilityDragSourceDescriptors ?? owner?.presenter?.dragOut?.descriptors(of: self, isElement: true) }
        set { super.accessibilityDragSourceDescriptors = newValue }
    }
    // Its node's drop point ahead of UIKit's own (DragInLink.swift, LLP 1094.002 D3)
    override var accessibilityDropPointDescriptors: [UIAccessibilityLocationDescriptor]? {
        get { owner.flatMap { $0.presenter?.dragIn?.dropPoints(of: $0) } ?? super.accessibilityDropPointDescriptors }
        set { super.accessibilityDropPointDescriptors = newValue }
    }
    #endif
}
#endif
