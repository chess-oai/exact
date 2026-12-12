#if os(iOS)
import UIKit
import ExactKit

/// A route header substitutes its family after the route hatch runs (LLP 1141.004 D1).
struct HeaderFamily {
    let id: Int
    let engine: TextEngine
    init(id: Int, engine: TextEngine) { self.id = id; self.engine = engine }

    init?(_ shape: HeaderShape) {
        guard let id = shape.family, let engine = shape.header.text else { return nil }
        self.init(id: id, engine: engine)
    }

    typealias Appearance = UINavigationBarAppearance
    typealias Attributes = ReferenceWritableKeyPath<Appearance, [NSAttributedString.Key: Any]>
    static let backAttributes: [Attributes] = [
        \.backButtonAppearance.normal.titleTextAttributes, \.backButtonAppearance.highlighted.titleTextAttributes,
        \.backButtonAppearance.disabled.titleTextAttributes, \.backButtonAppearance.focused.titleTextAttributes
    ]
    private static let itemAttributes: [Attributes] = [
        \.buttonAppearance.normal.titleTextAttributes, \.buttonAppearance.highlighted.titleTextAttributes,
        \.buttonAppearance.disabled.titleTextAttributes, \.buttonAppearance.focused.titleTextAttributes,
        \.doneButtonAppearance.normal.titleTextAttributes, \.doneButtonAppearance.highlighted.titleTextAttributes,
        \.doneButtonAppearance.disabled.titleTextAttributes, \.doneButtonAppearance.focused.titleTextAttributes
    ] + backAttributes
    private static let titleAttributes: [Attributes] = [\.titleTextAttributes, \.largeTitleTextAttributes]
    private static let stock = Appearance()

    func appearance(over base: Appearance, fonts: NavigationTitleInk.Fonts?, ownTitle: Bool, traits: UITraitCollection) -> Appearance {
        let copy = base.copy()
        let inlineSize = TextEngine.inlineBarPointSize(traits)
        let largeSize = UIFont.preferredFont(forTextStyle: .largeTitle, compatibleWith: traits).pointSize
        let available = id < 8 || engine.catalog[id]?.isEmpty == false
        for path in Self.titleAttributes + Self.itemAttributes {
            let large = path == \Appearance.largeTitleTextAttributes
            let title = large || path == \Appearance.titleTextAttributes
            if title, let authored = large ? fonts?.large : fonts?.title {
                copy[keyPath: path][.font] = ownTitle ? authored : font(authored)
                continue
            }
            if let back = fonts?.back, Self.backAttributes.contains(path) {
                copy[keyPath: path][.font] = HeaderShape.Item.barAttributeFont(font(back), traits: traits)
                continue
            }
            let stock = Self.stock[keyPath: path][.font] as? UIFont
            guard available else { continue }
            let size = large ? largeSize : inlineSize
            let normal: UIFont
            if let stock {
                normal = stock
            } else if title {
                let platform = NavigationTitleInk.platformFonts(traits)
                normal = large ? platform.large : platform.title
            } else {
                let index = Self.itemAttributes.firstIndex(of: path)!
                let normalPath = Self.itemAttributes[index - index % 4]
                normal = Self.stock[keyPath: normalPath][.font] as? UIFont
                    ?? HeaderShape.Item.titleFont(traits.modifyingTraits { $0.legibilityWeight = .regular })
            }
            var source = normal.withSize(size)
            if traits.legibilityWeight == .bold {
                let weight = TextEngine.controlWeight(normal)
                let heavier: UIFont.Weight = weight >= 700 ? .black : weight >= 600 ? .heavy : weight >= 500 ? .bold : .semibold
                source = .systemFont(ofSize: size, weight: heavier)
            }
            let resolved = font(source)
            copy[keyPath: path][.font] = title ? resolved : HeaderShape.Item.barAttributeFont(resolved, traits: traits)
        }
        return copy
    }

    /// Items without a written size or weight inherit their style's state appearances.
    /// Clearing just the font keeps colours and any other per-state attributes.
    static func applyItems(in route: RouteController, shape: HeaderShape?, family: HeaderFamily?) {
        let shapes = (shape?.leading ?? []) + (shape?.trailing ?? [])
        let traits = route.node.presenter?.session?.view?.traitCollection ?? route.traitCollection
        var authored: [ObjectIdentifier: UIFont] = [:]
        for entry in shapes {
            if let font = entry.font, let item = route.barItemsMade[entry.id]?.bar {
                authored[ObjectIdentifier(item)] = family.map { HeaderShape.Item.barAttributeFont($0.font(font), traits: traits) } ?? entry.barFont
            }
        }
        let navigationItem = route.navigationItem
        for item in (navigationItem.leftBarButtonItems ?? []) + (navigationItem.rightBarButtonItems ?? [])
            where item.customView == nil && item.image == nil && item.title?.isEmpty == false {
            let font = authored[ObjectIdentifier(item)]
            for state: UIControl.State in [.normal, .highlighted, .disabled, .focused] {
                var attributes = item.titleTextAttributes(for: state) ?? [:]
                guard attributes[.font] as? UIFont != font else { continue }
                attributes[.font] = font
                item.setTitleTextAttributes(attributes.isEmpty ? nil : attributes, for: state)
            }
        }
    }

    /// Liquid Glass retains the old font on an attached item even after its
    /// navigation item's appearance changes. Reattach the same items to make
    /// UIKit resolve their inherited titles without writing a font on them.
    static func refreshItems(in item: UINavigationItem) {
        for path: ReferenceWritableKeyPath<UINavigationItem, [UIBarButtonItem]?> in [\.leftBarButtonItems, \.rightBarButtonItems] {
            guard let items = item[keyPath: path], items.contains(where: {
                $0.customView == nil && $0.image == nil && $0.title?.isEmpty == false && $0.titleTextAttributes(for: .normal)?[.font] == nil
            }) else { continue }
            item[keyPath: path] = nil
            item[keyPath: path] = items
        }
    }

    /// An app can change one field on a copy of the item appearance. Import just
    /// its edits into the native slot, including removal of an attribute.
    static func nativeEdit(_ edit: Appearance?, after last: Appearance?, base: Appearance, ownFonts: Bool = true) -> Appearance? {
        guard let edit else { return nil }
        let last = last ?? base
        let result = edit.copy()
        func field<T: Equatable>(_ path: ReferenceWritableKeyPath<Appearance, T>) {
            if edit[keyPath: path] == last[keyPath: path] { result[keyPath: path] = base[keyPath: path] }
        }
        func attributes(_ path: Attributes) {
            let before = last[keyPath: path], after = edit[keyPath: path], underlying = base[keyPath: path]
            var values = after
            for key in Set(before.keys).union(after.keys).union(underlying.keys) {
                let owned = ownFonts && key == .font && (titleAttributes.contains(path) || itemAttributes.contains(path))
                let unchanged = (before[key] as? NSObject)?.isEqual(after[key]) ?? (after[key] == nil)
                if owned || unchanged { values[key] = underlying[key] }
            }
            result[keyPath: path] = values
        }
        field(\.backgroundEffect)
        field(\.backgroundColor)
        field(\.backgroundImage)
        field(\.backgroundImageContentMode)
        field(\.shadowImage)
        field(\.shadowColor)
        field(\.titlePositionAdjustment)
        if #available(iOS 27, *) { field(\.overrideUserInterfaceStyle) }
        if edit.backIndicatorImage == last.backIndicatorImage && edit.backIndicatorTransitionMaskImage == last.backIndicatorTransitionMaskImage {
            result.setBackIndicatorImage(base.backIndicatorImage, transitionMaskImage: base.backIndicatorTransitionMaskImage)
        }
        for path in titleAttributes { attributes(path) }
        if #available(iOS 26, *) { attributes(\.subtitleTextAttributes); attributes(\.largeSubtitleTextAttributes) }
        let buttons: [ReferenceWritableKeyPath<Appearance, UIBarButtonItemAppearance>] = [\.buttonAppearance, \.doneButtonAppearance, \.backButtonAppearance]
        let states: [KeyPath<UIBarButtonItemAppearance, UIBarButtonItemStateAppearance>] = [\.normal, \.highlighted, \.disabled, \.focused]
        for button in buttons {
            for state in states {
                let path = button.appending(path: state)
                attributes(path.appending(path: \.titleTextAttributes))
                field(path.appending(path: \.titlePositionAdjustment))
                field(path.appending(path: \.backgroundImage))
                field(path.appending(path: \.backgroundImagePositionAdjustment))
            }
        }
        return result
    }
}

extension NavigationHost {
    /// The fonts `route`'s bar takes from what its author wrote: its heading's, and its named Back control's size
    /// and weight where UIKit's back button shows that control's title (LLP 1069.011.001 D4).
    func barFonts(of shape: HeaderShape?, in route: RouteController) -> NavigationTitleInk.Fonts? {
        var back: UIFont?
        if route.pushed, !route.navigationItem.hidesBackButton, let control = namedBackControl(in: route), control.isNativeButton,
           let face = control.face, face.title?.isEmpty == false {
            back = HeaderShape.Item.authoredTitleFont(face, of: control)
        }
        return NavigationTitleInk.fonts(of: shape?.heading, level: shape?.level ?? 0, traits: route.traitCollection, back: back)
    }

    func observeHeaderTypography(in nav: UINavigationController) {
        guard let stack = stacks[ObjectIdentifier(nav)], !stack.observesHeaderFonts else { return }
        stack.observesHeaderFonts = true
        let refresh = { [weak self, weak presenter = livePresenter, weak nav, weak stack] in
            guard let self, presenter != nil, let nav, let stack, stacks[ObjectIdentifier(nav)] === stack else { return }
            for case let route as RouteController in nav.stackRoutes where route.titleInk.hasHeaderFamily && controllers[route.node.id] === route {
                guard let shape = HeaderShape.bar(of: route.node, back: backName, backIsUIKits: route.pushed),
                      let family = HeaderFamily(shape) else { continue }
                let fonts = barFonts(of: shape, in: route)
                route.titleInk.updateFamily(family, shape: shape, route: route, bar: nav.navigationBar,
                                            color: shape.heading?.ownUIColor("text_color"), fonts: fonts, transparent: RouteGeometry.transparentBar(route.node))
            }
        }
        (nav.navigationBar as? RouteNavigationBar)?.appearanceChanged = refresh
        nav.navigationBar.registerForTraitChanges([UITraitPreferredContentSizeCategory.self, UITraitLegibilityWeight.self]) {
            (_: UINavigationBar, _: UITraitCollection) in refresh()
        }
    }
}

extension HeaderFamily {
    /// UIKit resolves a text-style descriptor back to its system face even after withFamily.
    /// Carry the resolved weight, width and slant into the requested family instead.
    func font(_ base: UIFont) -> UIFont {
        let family = id
        let generic = family < 8 ? family : engine.catalog[family]?.first?.generic
        guard generic != nil || engine.catalog[family]?.isEmpty == false else { return base }
        let symbolic = base.fontDescriptor.symbolicTraits
        let stretch: CGFloat = symbolic.contains(.traitCondensed) ? 75 : symbolic.contains(.traitExpanded) ? 125 : 100
        let selected = engine.font(size: base.pointSize, weight: TextEngine.controlWeight(base), family: family,
                            italic: symbolic.contains(.traitItalic), stretch: stretch)
        // Named and bundled families already carry their resolved face URL,
        // variation coordinates, and CSS fallback cascade list from TextEngine.
        if generic == nil { return selected }
        var attributes = base.fontDescriptor.fontAttributes
        attributes.removeValue(forKey: .textStyle)
        attributes.removeValue(forKey: .name)
        attributes.removeValue(forKey: .family)
        attributes.removeValue(forKey: .cascadeList)
        var traits = (base.fontDescriptor.object(forKey: .traits) as? [UIFontDescriptor.TraitKey: Any] ?? [:])
            .filter { [.weight, .width, .slant].contains($0.key) }
        traits[.symbolic] = symbolic.intersection([.traitBold, .traitItalic, .traitCondensed, .traitExpanded, .traitVertical]).rawValue
        attributes[.traits] = traits
        let descriptor = selected.fontDescriptor.addingAttributes(attributes)
        let cascade = selected.fontDescriptor.fontAttributes[.cascadeList]
        let result = cascade.map { descriptor.addingAttributes([.cascadeList: $0]) } ?? descriptor
        return UIFont(descriptor: result, size: base.pointSize)
    }
}
#endif
