// @ref LLP 1123 D15 — iOS/iPadOS split view and tab sidebar controls. Each maps to one UIKit
// property on `UISplitViewController` or `UITabBarController.sidebar`. Exact owns each property
// only while its attribute is set, applies it after the batch that changes it, and restores
// UIKit's default when the attribute goes.
#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

/// Properties Exact currently owns on a `SplitIOS`'s `UISplitViewController`.
struct SplitControlsState {
    var owned: Set<String> = []
}

#if os(iOS)
/// Properties Exact currently owns on a `NavigationHost`'s `UITabBarController.sidebar`.
struct SidebarControlsState {
    var owned: Set<String> = []
    var savedHidden: Bool?
}
#endif

extension SplitIOS {
    enum ColumnWidth: Equatable {
        case automatic
        case length(CGFloat)
        case fraction(CGFloat)
    }

    static func trimmedProp(_ node: NodeView?, _ name: String) -> String? {
        guard let raw = node?.props[name]?.trimmingCharacters(in: .whitespaces), !raw.isEmpty else { return nil }
        return raw
    }

    /// Parses a positive finite point/px length (`"280"`, `"280px"`, `"280.5px"`).
    static func parseLength(_ raw: String?) -> CGFloat? {
        guard let raw, raw != "auto" else { return nil }
        let body = raw.hasSuffix("px") ? String(raw.dropLast(2)) : raw
        guard !body.isEmpty, !body.hasPrefix("+"), !body.hasPrefix("-"),
              body.unicodeScalars.allSatisfy({ !CharacterSet.whitespacesAndNewlines.contains($0) }),
              let value = Double(body), value.isFinite, value > 0 else { return nil }
        return CGFloat(value)
    }

    /// Parses `<length> | <percentage> | auto` for a preferred column width attribute.
    static func parseColumnWidth(_ raw: String?) -> ColumnWidth {
        guard let raw, raw != "auto" else { return .automatic }
        if raw.hasSuffix("%") {
            let body = String(raw.dropLast())
            guard !body.isEmpty, !body.hasPrefix("+"), !body.hasPrefix("-"),
                  body.unicodeScalars.allSatisfy({ !CharacterSet.whitespacesAndNewlines.contains($0) }),
                  let percent = Double(body), percent.isFinite, percent > 0, percent <= 100 else {
                return .automatic
            }
            return .fraction(CGFloat(percent / 100.0))
        }
        return parseLength(raw).map(ColumnWidth.length) ?? .automatic
    }

    static func parseDisplayMode(_ raw: String?) -> UISplitViewController.DisplayMode {
        switch raw {
        case "secondary-only": return .secondaryOnly
        case "one-beside-secondary": return .oneBesideSecondary
        case "one-over-secondary": return .oneOverSecondary
        case "two-beside-secondary": return .twoBesideSecondary
        case "two-over-secondary": return .twoOverSecondary
        case "two-displace-secondary": return .twoDisplaceSecondary
        default: return .automatic
        }
    }

    static func parseSplitBehavior(_ raw: String?) -> UISplitViewController.SplitBehavior {
        switch raw {
        case "tile": return .tile
        case "overlay": return .overlay
        case "displace": return .displace
        default: return .automatic
        }
    }

    /// Applies the split's D15 column width, min/max, display mode, and behavior controls from
    /// `node` (the root route projecting the split), plus numeric `navigationSplit` widths from the
    /// root and (in a three-column split) mounted middle route when the explicit width attribute is unsaid.
    /// Returns whether any UIKit property changed.
    @discardableResult
    func applyControls(from node: NodeView?, middle: NodeView? = nil) -> Bool {
        var changed = false

        func own(_ name: String, value: String?, _ write: (String?) -> Bool) {
            guard value != nil || controls.owned.contains(name) else { return }
            if write(value) { changed = true }
            if value == nil { controls.owned.remove(name) } else { controls.owned.insert(name) }
        }

        func own(_ name: String, _ write: (String?) -> Bool) {
            own(name, value: Self.trimmedProp(node, name), write)
        }

        func writeWidth(
            _ raw: String?,
            width: ReferenceWritableKeyPath<UISplitViewController, CGFloat>,
            fraction: ReferenceWritableKeyPath<UISplitViewController, CGFloat>
        ) -> Bool {
            let auto = UISplitViewController.automaticDimension
            let targetWidth: CGFloat
            let targetFraction: CGFloat
            switch Self.parseColumnWidth(raw) {
            case .automatic:
                targetWidth = auto
                targetFraction = auto
            case .length(let points):
                targetWidth = points
                targetFraction = auto
            case .fraction(let share):
                targetWidth = auto
                targetFraction = share
            }
            var wrote = false
            // Reset the inactive counterpart before writing the active representation
            if targetWidth == auto, controller[keyPath: width] != auto {
                controller[keyPath: width] = auto
                wrote = true
            }
            if targetFraction == auto, controller[keyPath: fraction] != auto {
                controller[keyPath: fraction] = auto
                wrote = true
            }
            if targetWidth != auto, controller[keyPath: width] != targetWidth {
                controller[keyPath: width] = targetWidth
                wrote = true
            }
            if targetFraction != auto, controller[keyPath: fraction] != targetFraction {
                controller[keyPath: fraction] = targetFraction
                wrote = true
            }
            return wrote
        }

        func writeLimit(_ raw: String?, _ path: ReferenceWritableKeyPath<UISplitViewController, CGFloat>) -> Bool {
            let target = Self.parseLength(raw) ?? UISplitViewController.automaticDimension
            guard controller[keyPath: path] != target else { return false }
            controller[keyPath: path] = target
            return true
        }

        let primaryWidthRaw = Self.trimmedProp(node, "navigationPrimaryColumnWidth")
            ?? rule?.width.map { String(Int($0)) }
        let suppWidthRaw = Self.trimmedProp(node, "navigationSupplementaryColumnWidth")
            ?? Self.trimmedProp(middle, "navigationSupplementaryColumnWidth")
            ?? (triple ? rule?.middleSplit?.width.map { String(Int($0)) } : nil)

        own("navigationPrimaryColumnWidth", value: primaryWidthRaw) {
            writeWidth($0, width: \.preferredPrimaryColumnWidth, fraction: \.preferredPrimaryColumnWidthFraction)
        }
        own("navigationSupplementaryColumnWidth", value: suppWidthRaw) {
            writeWidth($0, width: \.preferredSupplementaryColumnWidth, fraction: \.preferredSupplementaryColumnWidthFraction)
        }
        own("navigationPrimaryColumnMinWidth") { writeLimit($0, \.minimumPrimaryColumnWidth) }
        own("navigationPrimaryColumnMaxWidth") { writeLimit($0, \.maximumPrimaryColumnWidth) }
        own("navigationSupplementaryColumnMinWidth") { writeLimit($0, \.minimumSupplementaryColumnWidth) }
        own("navigationSupplementaryColumnMaxWidth") { writeLimit($0, \.maximumSupplementaryColumnWidth) }

        #if os(iOS)
        if #available(iOS 26.0, *) {
            own("navigationInspectorWidth") {
                writeWidth($0, width: \.preferredInspectorColumnWidth, fraction: \.preferredInspectorColumnWidthFraction)
            }
            own("navigationInspectorMinWidth") { writeLimit($0, \.minimumInspectorColumnWidth) }
            own("navigationInspectorMaxWidth") { writeLimit($0, \.maximumInspectorColumnWidth) }
        }
        #endif

        own("navigationSplitDisplayMode") { raw in
            let target = Self.parseDisplayMode(raw)
            guard controller.preferredDisplayMode != target else { return false }
            controller.preferredDisplayMode = target
            return true
        }
        own("navigationSplitBehavior") { raw in
            let target = Self.parseSplitBehavior(raw)
            guard controller.preferredSplitBehavior != target else { return false }
            controller.preferredSplitBehavior = target
            return true
        }

        return changed
    }
}

extension NavigationHost {
    /// Applies D15 tab sidebar controls from the navigation root's tablist onto
    /// `UITabBarController.sidebar`.
    func syncSidebarControls(_ tablist: NodeView) {
        #if os(iOS)
        guard #available(iOS 18.0, *), let tabs = tabController, tabOwner === tabs,
              !ExactEnv.authoredChrome, !tablistAppearanceNone else { return }
        let sidebar = tabs.sidebar
        var changed = false

        func own(_ name: String, _ write: (String?) -> Bool) {
            let value = SplitIOS.trimmedProp(tablist, name)
            guard value != nil || sidebarControls.owned.contains(name) else { return }
            if write(value) { changed = true }
            if value == nil { sidebarControls.owned.remove(name) } else { sidebarControls.owned.insert(name) }
        }

        if #available(iOS 27.0, *) {
            own("navigationSidebarPlacement") { raw in
                let target: UITabBarController.Sidebar.Placement = switch raw {
                case "sidebar": .sidebar
                case "tab-bar": .tabBar
                default: .automatic
                }
                guard sidebar.preferredPlacement != target else { return false }
                sidebar.preferredPlacement = target
                return true
            }
        }

        own("navigationSidebarLayout") { raw in
            let target: UITabBarController.Sidebar.Layout = switch raw {
            case "overlap": .overlap
            case "tile": .tile
            default: .automatic
            }
            guard sidebar.preferredLayout != target else { return false }
            sidebar.preferredLayout = target
            return true
        }

        let hiddenRaw = SplitIOS.trimmedProp(tablist, "navigationSidebarHidden")
        if let hiddenRaw, hiddenRaw == "true" || hiddenRaw == "false" {
            if !sidebarControls.owned.contains("navigationSidebarHidden") {
                sidebarControls.savedHidden = sidebar.isHidden
                sidebarControls.owned.insert("navigationSidebarHidden")
            }
            let target = hiddenRaw == "true"
            if sidebar.isHidden != target {
                sidebar.isHidden = target
                changed = true
            }
        } else if sidebarControls.owned.contains("navigationSidebarHidden") {
            sidebarControls.owned.remove("navigationSidebarHidden")
            if let saved = sidebarControls.savedHidden, sidebar.isHidden != saved {
                sidebar.isHidden = saved
                changed = true
            }
            sidebarControls.savedHidden = nil
        }

        if changed {
            tabs.viewIfLoaded?.setNeedsLayout()
            presenter.owners.publish()
        }
        #endif
    }
}
#endif
