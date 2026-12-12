#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

/// A route whose first child is a `header` holding exactly one heading
/// (LLP 1035.001 D9's header-shaped route). The bar shows the heading as
/// its title — large for a level-1 heading, inline for any other — and the
/// header's buttons as its items, those before the heading leading and
/// those after it trailing, each pressing its authored button. The stack's
/// Back control is UIKit's back button, never an item. A header with no
/// heading that holds only what the bar places is a bar with no title,
/// its items trailing (`exact_kernel::bars`). iOS does not paint the
/// header; the web and the agent do (LLP 1021 D4's one presentation).
struct HeaderShape: Equatable {
    /// The box a bar button's author gave it, which the bar draws its face in:
    /// the border box (the item's control) and the border and padding between
    /// it and the content box the face fills (LLP 1115: the author's geometry wins).
    struct FaceBox: Equatable {
        let size: CGSize
        let insets: UIEdgeInsets
        /// The box the face fills: the border box less its border and padding, never negative.
        var content: CGSize {
            CGSize(width: max(0, size.width - insets.left - insets.right),
                   height: max(0, size.height - insets.top - insets.bottom))
        }
        /// The border box centred on the item's frame, which UIKit gives no frame of that size.
        func frame(in item: CGRect) -> CGRect {
            CGRect(x: item.midX - size.width / 2, y: item.midY - size.height / 2, width: size.width, height: size.height)
        }
        /// Where a `face`-sized image sits in `item`: centred in the content box its insets leave.
        func faceFrame(_ face: CGSize, in item: CGRect) -> CGRect {
            let box = frame(in: item)
            return CGRect(x: box.minX + insets.left + (content.width - face.width) / 2,
                          y: box.minY + insets.top + (content.height - face.height) / 2,
                          width: face.width, height: face.height)
        }
        var key: String { "\(size.width)x\(size.height):\(insets.top),\(insets.right),\(insets.bottom),\(insets.left)" }
    }

    struct Item: Equatable {
        let id: UInt32, title: String, symbol: String?, label: String?, disabled: Bool, accessibilityDisabled: Bool
        /// The button's `testId`: the item's `accessibilityIdentifier`, so
        /// XCUITest and Maestro address it as any other node (LLP 1116 D2).
        let testId: String?
        let toolbarGroup: UInt32?
        /// A face drawn from the button's one filled box (an avatar or a
        /// badge: a shape holding a text or a symbol), when the button has
        /// one: the item's image, in the box's own colours and corners.
        let badge: BadgeFace?
        /// The box its author gave the button, which the face fills: a replaced
        /// header has no frame to give it (LLP 1115).
        let faceBox: FaceBox?
        /// A dot or string badge beside the item's face (`UIBarButtonItem.badge`
        /// on iOS 26+ and `composite(onto:)` before 26 when size and full-round shape
        /// are unsaid; overlay at `frame(in:)` on iOS when authored; #2489, #3417).
        let itemBadge: BarItemBadge?
        let usesNativeBadge: Bool
        let nameIncludesBadge: Bool
        var paintsAuthoredBadge: Bool {
            #if os(iOS)
            itemBadge?.usesAuthoredGeometry(usesSystemBadge: usesNativeBadge) == true
            #else
            false
            #endif
        }
        var usesSystemBadge: Bool { usesNativeBadge && itemBadge != nil && !paintsAuthoredBadge }
        var usesCompositedBadge: Bool { !usesNativeBadge && itemBadge != nil && !paintsAuthoredBadge }
        /// ARIA `aria-pressed` tri-state (`"true"`, `"false"`, `"mixed"`),
        /// exposed via accessibility traits/value without setting `isSelected`.
        let pressed: String?
        let darkScheme: Bool
        #if os(tvOS)
        let dot: BarDotFace?
        #endif
        let hasPaintedFace: Bool
        /// Whether the button opens a menu-shaped popover or a confirmation
        /// (`MenuHost.pullsDown`): the item's menu, its rows read when it
        /// opens, as LLP 1021 D3's pull-down. Any other popover opens as
        /// itself, from the item (`MenuHost.openFromBar`).
        let menu: Bool
        /// The popover's `aria-label`: the menu's title, as an in-page
        /// button's is (MenusIOS: "Open location in", "Sort by").
        let menuTitle: String
        /// The menu button's `menuOrder` (`MenuHost.order`).
        let menuOrder: String
        /// A native button's prominent style: a prominent bar item (iOS 26),
        /// as LLP 1069.011.000 D2 maps `NSToolbarItem`.
        let prominent: Bool
        /// A native button's `glass` or `clear-glass` style: a glass capsule
        /// of its own, not the one iOS 26 shares among adjacent items
        /// (`sharesBackground`). A bar item has no clear variant.
        let ownGlass: Bool
        /// The colour the author gave the item's face, light and dark: a
        /// symbol's tint, else a `color` written on its title's text, else
        /// one written on the button itself. Nil
        /// (UIKit's tint, the platform default) for a colour the button
        /// only inherits or the compiler implied.
        let tint: [[Double]]?
        /// Whether that colour is the tint itself: the item's tint then, its node's `ownAccent` or the bar's
        let followsTint: Bool
        /// The item's own tint (`UIBarButtonItem.tintColor`): an `accent-color` written on the
        /// button or between it and the header (LLP 1069.011.000 D2), a prominent item's fill and a
        /// plain one's face where no `color` says otherwise. Nil, the bar's tint. A changed accent
        /// is a new colour (`applyAccentTint`), so `face` names it by identity.
        let accent: UIColor?
        /// A native button's title font where its face's rows give a size or
        /// a weight (LLP 1069.011.001 D4), as its in-page control draws it:
        /// the item's title in it, so its glass fits those words. Nil is
        /// UIKit's bar title font.
        let font: UIFont?
        /// `font` written into `UIBarButtonItem.titleTextAttributes`: pre-stepped
        /// under Bold Text on iOS so UIKit's own bar-label step does not step the
        /// kernel-stepped system weight a second time.
        let barFont: UIFont?
        let active: NativeButtonState
        let activeTitleColor: BatchValue?
        var supportsActiveColor: Bool { symbol == nil && !hasPaintedFace && !hosted }
        /// A readout (LLP 1141.004 D1), which nothing presses, or a bar button
        /// that declares `drop` (LLP 1094.002 D5): an item whose custom view
        /// holds the element's own views (`BarHostedIOS.swift`).
        let hosted: Bool
        /// Whether pressing the item acts: false only for a readout
        let actionable: Bool
        /// Whether the button declares `springload="true"` (LLP 1094.002 D5)
        let springload: Bool
        /// The font UIKit draws a plain bar item's title in at `traits`, which
        /// it does not publish: the system font at the body style's size, the
        /// text size held between Large and extra-extra-large
        /// (`TextEngine.inlineBarPointSize`); medium in the 26 design and bold
        /// under Bold Text, as `testTheUnsaidTitleFontIsUIKits` reads them
        /// from a laid-out bar; regular in the design before it, which no test
        /// links, and semibold under Bold Text. A row its author left unsaid
        /// keeps this one's size or weight; the kernel has stepped the weights
        /// it sends.
        static func titleFont(_ traits: UITraitCollection) -> UIFont {
            let bold = traits.legibilityWeight == .bold, size = TextEngine.inlineBarPointSize(traits)
            if #available(iOS 26.0, *), LinkedDesign.liquidGlass { return .systemFont(ofSize: size, weight: bold ? .bold : .medium) }
            return .systemFont(ofSize: size, weight: bold ? .semibold : .regular)
        }
        #if os(iOS)
        /// `font` for the face of `button`: a bar item's, and UIKit's Back title's for the named Back control.
        static func authoredTitleFont(_ face: ButtonFace?, of button: NodeView) -> UIFont? {
            guard let rows = face?.rows.title, rows["font_size"] != nil || rows["font_weight"] != nil else { return nil }
            // At the page's traits, as the kernel's control text is (`controlTextChanged`): the batch a text size
            // change sends is applied before UIKit gives the button its new traits, and a covered route's button is
            // in no window to be given them
            let traits = button.presenter?.session?.view?.traitCollection ?? button.traitCollection
            return ButtonConfigurationIOS.font(titleFont(traits), rows: rows)
        }

        /// UIKit steps a system font written to a bar item's `titleTextAttributes` under Bold Text
        /// (`100→200, 200→300, 300→400, 400→600, 500→700, 600→800, 700+→900`), after the kernel
        /// (and `titleFont`) already stepped it once. Pre-step down so the bar draws the target
        /// weight instead of double-stepping it. Non-system fonts and intermediate variation weights
        /// are not stepped by UIKit and pass through unchanged.
        static func barAttributeFont(_ font: UIFont, traits: UITraitCollection) -> UIFont {
            guard traits.legibilityWeight == .bold,
                  font.familyName == UIFont.systemFont(ofSize: font.pointSize).familyName else { return font }
            let weight = TextEngine.controlWeight(font), size = font.pointSize
            let adjusted: Int? = switch weight {
            case 200: 100
            case 300: 200
            case 400: 300
            case 500: 501 // 1 unit off named medium so UIKit draws ~500 instead of stepping 500→700
            case 600: 400
            case 700: 500
            case 800: 600
            case 900: 700
            default: nil
            }
            guard let adjusted else { return font }
            return TextEngine.cssWeight(adjusted, size: size) { UIFont.systemFont(ofSize: size, weight: TextEngine.namedWeight($0)) }
        }
        #endif

        /// The box a bar button's face fills, when its author wrote both a width
        /// and a height: the border box (the button's control) and the border and
        /// padding per edge, which a header the bar replaces has no frame to give
        /// (LLP 1115: the author's geometry wins).
        static func faceBox(_ button: NodeView) -> FaceBox? {
            guard button.wrote("width"), button.wrote("height"),
                  let width = button.style["width"]?.number, let height = button.style["height"]?.number else { return nil }
            let border = button.number("border_width")
            let insets = UIEdgeInsets(
                top: button.number("border_width_top", border) + button.number("padding_top"),
                left: button.number("border_width_left", border) + button.number("padding_left"),
                bottom: button.number("border_width_bottom", border) + button.number("padding_bottom"),
                right: button.number("border_width_right", border) + button.number("padding_right"))
            // A border box's width and height include its border and padding; a content box's are its own.
            let box = button.style["box_sizing"]?.string == "border-box"
            let size = box
                ? CGSize(width: width, height: height)
                : CGSize(width: width + insets.left + insets.right, height: height + insets.top + insets.bottom)
            return FaceBox(size: CGSize(width: min(max(size.width, 0), BadgeFace.maximumWidth),
                                        height: min(max(size.height, 0), BadgeFace.maximumHeight)), insets: insets)
        }

        init(_ button: NodeView, hosted: Bool = false, actionable: Bool = true, usesNativeBadge: Bool = Self.usesNativeBarBadge) {
            var symbol: String?, text = "", ink: (NodeView, String)?
            // A native button's children are its face, not views (LLP 1069.011.000 D1).
            let face = button.isNativeButton ? button.face : nil
            var customBadge: (UInt32, BarItemBadge)?
            if let face {
                symbol = face.symbol
                text = face.title ?? ""
            } else {
                // Scan direct shown children (including flat-leaf dot boxes) first so a sibling badge's text never leaks into `title`.
                let flats = button.presenter?.flats
                var found: [(UInt32, BarItemBadge)] = []
                for child in Self.shown(button) {
                    if let parsed = BarItemBadge(custom: child, on: button) { found.append((child.id, parsed)) }
                }
                for cid in flats?.children(of: button.id) ?? [] {
                    if let leaf = flats?.leaves[cid], let parsed = BarItemBadge(leaf: leaf, on: button) { found.append((cid, parsed)) }
                }
                func walk(_ node: NodeView, skip: UInt32?) {
                    for child in Self.shown(node) where child.id != skip {
                        if child.kind == "image", !child.cssVisibilityHidden, let name = child.faceSymbol {
                            if symbol == nil { symbol = name; ink = (child, "text_color") }
                        } else if child.isParagraph, child.accessibilityExposed, text.isEmpty {
                            text = child.drawnContent; ink = ink ?? (child, "text_color")
                        }
                        else { walk(child, skip: nil) }
                    }
                }
                let candidate = found.count == 1 ? found[0] : nil
                walk(button, skip: candidate?.0)
                if let candidate, symbol != nil || !text.isEmpty {
                    customBadge = candidate
                } else if candidate != nil {
                    // Single filled box with no sibling face: leave it to `BadgeFace` / `BarDotFace`.
                    walk(button, skip: nil)
                }
            }
            // Up the authored tree: a hosted element the bar lifted keeps its group.
            var grouped: UInt32?, header: NodeView?
            if let presenter = button.presenter {
                for case let node as NodeView in presenter.logicalAncestry(of: button).dropFirst() {
                    if node.props["semanticTag"] == "header" { header = node; break }
                    #if os(iOS)
                    if node.props["toolbarPlacement"] == "bottom" { header = node; break }
                    #endif
                    if grouped == nil, node.props["accessibilityRole"] == "group" { grouped = node.id }
                }
            }
            accent = hosted ? nil : header.flatMap { owner in
                owner.props["toolbarPlacement"] == "bottom" ? button.ownAccent : button.accent(below: owner)
            }
            toolbarGroup = grouped
            id = button.id
            testId = button.props["testId"]
            self.hosted = hosted
            self.actionable = actionable
            self.springload = button.props["springload"] == "true"
            let authoredBox = Self.faceBox(button)
            badge = button.isNativeButton || hosted ? nil : BadgeFace(button, container: authoredBox?.content)
            faceBox = badge == nil ? nil : authoredBox
            itemBadge = hosted || badge != nil ? nil : face?.itemBadge.flatMap { BarItemBadge(native: $0, on: button) } ?? customBadge?.1
            self.usesNativeBadge = usesNativeBadge
            pressed = hosted ? nil : button.props["accessibilityPressed"].flatMap { ["true", "false", "mixed"].contains($0) ? $0 : nil }
            darkScheme = button.drawsDark
            #if os(tvOS)
            dot = badge == nil && symbol == nil && text.isEmpty ? BarDotFace(button) : nil
            hasPaintedFace = badge != nil || dot != nil
            #else
            hasPaintedFace = badge != nil
            #endif
            let invocation = button.presenter?.invocation(of: button)
            #if os(iOS)
            if hosted {
                menu = button.presenter?.menus.hostedBarPresentation(of: button) == .menu
            } else {
                menu = invocation.map { $0.opensPopover && button.presenter?.menus.pullsDown($0.target) == true } == true
            }
            #else
            menu = invocation.map { $0.opensPopover && button.presenter?.menus.pullsDown($0.target) == true } == true
            #endif
            menuTitle = menu ? invocation?.target.menuTitle ?? "" : ""
            menuOrder = menu ? button.props["menuOrder"] ?? "" : ""
            self.symbol = symbol
            title = text
            let readoutOnly = hosted && !actionable
            let contentName = readoutOnly ? "" : (face.map { $0.accessibleTitle ?? "" } ?? button.exposedContent(naming: true))
            nameIncludesBadge = !hosted && face == nil && button.authoredLabel == nil && customBadge != nil
            let authored = button.authoredLabel ?? face?.label
            let allHiddenText = !text.isEmpty && contentName.isEmpty && symbol == nil
            label = readoutOnly ? nil : authored ?? (contentName.isEmpty ? (allHiddenText ? "" : nil) : contentName)
            // An inert button is no enabled item, as in the page.
            disabled = button.disabled || button.inert
            accessibilityDisabled = button.ariaUnavailable
            prominent = ["filled", "bordered-prominent", "prominent-glass", "prominent-clear-glass"].contains(face?.style ?? "")
            // A badge (an avatar) on a button that asks for glass sits in its own capsule, as a glass button does.
            ownGlass = ["glass", "clear-glass"].contains(face?.style ?? "")
                || (badge != nil && Materials.glass(button.props["backgroundMaterial"]))
            #if os(tvOS)
            // tvOS's bar title font is not measured: its own stays.
            font = nil
            barFont = nil
            #else
            let authoredFont = Self.authoredTitleFont(face, of: button)
            font = authoredFont
            let fontTraits = button.presenter?.session?.view?.traitCollection ?? button.traitCollection
            barFont = authoredFont.map { Self.barAttributeFont($0, traits: fontTraits) }
            #endif
            // The platform's tint unless the author said otherwise (LLP
            // 1115.000 D2): a `color` written on the symbol, else on the title's
            // text, else on the button, a platform colour as much as a literal.
            // One the button only inherits, or a sheet wrote, is unsaid.
            // Read from the node it is written on, the tint in it as a value (`carriedTint`)
            active = NativeButtonState(button)
            let ownership = face.map { NativeButtonState.colorOwnership($0.rows) }
            let ownsTitle = ownership?.title ?? (ink?.0.wrote("text_color") == true)
            activeTitleColor = symbol == nil && !hasPaintedFace && !hosted && !ownsTitle
                && active.style.keys.allSatisfy { $0 == "press_color" } ? active.style["press_color"] : nil
            let source = ink.flatMap { $0.0.ownColor("text_color") != nil ? $0.0 : nil } ?? (button.ownColor("text_color") != nil ? button : nil)
            let faceInk: BatchValue? = face.flatMap { face in
                if face.symbol != nil, ownership?.image == true,
                   let ink = face.rows.symbol["tint_color"] ?? face.rows.symbol["text_color"] { return ink }
                return ownsTitle ? face.rows.title["text_color"] : nil
            }
            followsTint = (faceInk ?? source?.style["text_color"])?.tintAlpha == 1
            if followsTint {
                tint = nil
            } else if let faceInk {
                let pair = [false, true].compactMap { dark in
                    faceInk.channels(dark: dark, contrast: button.drawsHighContrast, elevated: button.drawsElevated, tint: faceInk.namesTint ? button.carriedTint : nil)
                }
                tint = pair.count == 2 ? pair : nil
            } else if let source, let light = source.carriedChannels("text_color", dark: false), let dark = source.carriedChannels("text_color", dark: true) {
                tint = [light, dark]
            } else {
                tint = nil
            }
        }
        /// `node`'s children that show (none `display: none`).
        static func shown(_ node: NodeView) -> [NodeView] {
            NodeView.committed(node.container.subviews).filter { $0.style["display"]?.string != "none" }
        }
        /// Everything a bar item is made from. A hosted element is not: its
        /// views follow it in place (`BarHosted.show`).
        var source: String {
            if hosted {
                if actionable {
                    return "\(face):\(disabled):\(accessibilityDisabled):\(springload)"
                }
                return face
            }
            return "\(face):\(disabled):\(accessibilityDisabled):\(springload)"
        }
        static var usesNativeBarBadge: Bool {
            #if os(iOS)
            if #available(iOS 26.0, *) { return true }
            #endif
            return false
        }
        /// `source` but for whether the item is enabled.
        var face: String {
            if hosted {
                if actionable {
                    return "hosted-action:\(toolbarGroup.map(String.init) ?? ""):\(id):\(testId ?? ""):\(menu):\(menuTitle):\(menuOrder):\(label ?? ""):\(title)"
                }
                return "hosted:\(toolbarGroup.map(String.init) ?? ""):\(id):\(testId ?? "")"
            }
            #if os(tvOS)
            let paintedFace = badge?.source ?? dot?.source ?? ""
            #else
            let paintedFace = badge?.source ?? ""
            #endif
            return "\(toolbarGroup.map(String.init) ?? ""):\(id):\(title):\(symbol ?? ""):\(label ?? ""):\(nameIncludesBadge):\(prominent):\(ownGlass):\(paintedFace):\(faceBox?.key ?? ""):\(itemBadge?.source ?? ""):\(usesCompositedBadge ? darkScheme : false):\(pressed ?? ""):\(menu):\(menuTitle):\(menuOrder):\(tint ?? []):\(followsTint):\(accent.map { "\(ObjectIdentifier($0))" } ?? ""):\(barFont.map { "\($0.fontName) \($0.pointSize) \(TextEngine.controlWeight($0))" } ?? ""):\(testId ?? ""):\(activeSignature)"
        }
        func hasSameImage(as other: Item) -> Bool {
            #if os(tvOS)
            guard dot == other.dot else { return false }
            #endif
            if usesCompositedBadge != other.usesCompositedBadge
                || (usesCompositedBadge && (itemBadge != other.itemBadge || darkScheme != other.darkScheme)) {
                return false
            }
            return symbol == other.symbol && badge == other.badge && faceBox == other.faceBox
        }
        func image(dimmed: Bool) -> UIImage? {
            #if os(tvOS)
            if let dot { return dot.image(dimmed: dimmed) }
            #endif
            if let badge {
                let face = badge.image(dimmed: dimmed)
                // The item's control is the button's authored border box, and its face sits in
                // the content box the border and padding leave: UIKit's glass capsule fits the
                // authored box (LLP 1115). An authored box with no extent draws no face.
                guard let faceBox else { return face }
                guard faceBox.size.width > 0, faceBox.size.height > 0 else { return UIImage() }
                // The face already fills the whole box only when no inset moves it.
                if faceBox.insets == .zero, faceBox.size == face.size { return face }
                return UIGraphicsImageRenderer(size: faceBox.size).image { _ in
                    guard face.size.width > 0, face.size.height > 0 else { return }
                    face.draw(in: faceBox.faceFrame(face.size, in: CGRect(origin: .zero, size: faceBox.size)))
                }.withRenderingMode(.alwaysOriginal)
            }
            guard let base = symbol.flatMap({ FaceSymbol.image($0, points: FaceSymbol.barItemPoints) }) else { return nil }
            if usesCompositedBadge, let itemBadge {
                let iconTint = accent ?? SystemColor.tint(1)
                return itemBadge.composite(onto: base, tint: iconTint, dimmed: dimmed, dark: darkScheme)
            }
            return base
        }
        #if os(iOS)
        func paintBadge(for frame: CGRect, visibleBounds: CGRect, traits: UITraitCollection,
                        dimmed: Bool, rtl: Bool, barTint: UIColor?, buttonAccent: UIColor?,
                        restingBarTint: UIColor? = nil, sharedBackground: Bool = false,
                        wrapsLongCount: Bool = BarItemBadge.wrapsNativeBarBadge) -> (image: UIImage, frame: CGRect)? {
            guard paintsAuthoredBadge, let itemBadge else { return nil }
            let dark = traits.userInterfaceStyle == .dark
            let tintSource = accent ?? buttonAccent ?? (usesNativeBadge || !dimmed ? barTint : restingBarTint)
            // Before iOS 26, full `@tint` matches `composite(onto:)` by staying undimmed:
            // resolve against appearance/contrast/level traits without the bar's dimmed tint trait,
            // and fall back in `paint` to `bgLight`/`bgDark` (already resolved from `carriedTint`) when nil.
            let resolveTraits = usesNativeBadge ? traits : UITraitCollection(traitsFrom: [
                UITraitCollection(userInterfaceStyle: traits.userInterfaceStyle),
                UITraitCollection(accessibilityContrast: traits.accessibilityContrast),
                UITraitCollection(userInterfaceLevel: traits.userInterfaceLevel),
            ])
            let badgeTint = tintSource?.resolvedColor(with: resolveTraits)
            let glyphSize = !usesNativeBadge
                ? symbol.flatMap { FaceSymbol.image($0, points: FaceSymbol.barItemPoints)?.size }
                : nil
            return itemBadge.paint(for: frame, visibleBounds: visibleBounds, tint: badgeTint,
                                   dimmed: dimmed, dark: dark, rtl: rtl, scale: traits.displayScale,
                                   usesSystemBadge: usesNativeBadge, sharedBackground: sharedBackground,
                                   glyphSize: glyphSize, wrapsLongCount: wrapsLongCount)
        }
        #endif
        private var activeSignature: String {
            let values = active.style.mapValues(\.any)
            guard !values.isEmpty, let data = try? JSONSerialization.data(withJSONObject: values, options: [.sortedKeys]) else { return "" }
            return String(decoding: data, as: UTF8.self) + String(activeTitleColor != nil)
        }
    }
    let header: NodeView
    let family: Int?
    let heading: NodeView?
    package let title: String

    /// A tablist supplies its own title view. Without a heading, name the
    /// navigation item from this route so UIKit needn't announce its class.
    /// Keep the heading itself separate for back history (§9.8, #4145).
    func itemTitle(in route: RouteController) -> String {
        guard segments != nil, heading == nil, let head = route.node.props["headTitle"],
              !head.unicodeScalars.allSatisfy(\.properties.isWhitespace) else { return title }
        return head
    }
    let level: Int
    let leading: [Item], trailing: [Item]
    /// The header's `input type="search"`, if it has one: the item's
    /// search controller (LLP 1075.003 §9.6).
    let search: NodeView?
    /// The header's tablist of text tabs, if it has one: the item's title
    /// view, a segmented control (LLP 1075.003 §9.8).
    let segments: NodeView?
    /// What the heading's group holds besides it (an avatar, a subtitle) and
    /// whether pressing it does something: the item's title, richer (§9.10).
    let group: HeaderTitle?
    /// The header's nodes the bar places (`presents`): the heading, every
    /// item's button (the Back control's too), the search field, the
    /// tablist when it has tabs for the segmented title, and what the title
    /// shows of the heading's group.
    let placed: [NodeView]
    /// The readouts the bar shows in views of their own (LLP 1141.004 D1),
    /// lifted out of the header rather than hidden with it.
    let hosted: [NodeView]
    /// The buttons and links `visibility` hides whole, which have no item: the agent's
    /// tap on one is refused.
    let unseen: [NodeView]
    /// Explicit opt-outs stay in the authored header with their descendants.
    let authored: [NodeView]
    let authoredBack: Bool

    /// `back` names the stack's Back control, left to UIKit's back button
    /// when there is one (`backIsUIKits`): the root of a presented stack
    /// has none, so there it is an item like the others.
    init?(route: NodeView, back: String?, backIsUIKits: Bool = true, projected: Bool = false, routeFamily: Bool = false) {
        let back = NavigationBack.name(back)
        // What is header-shaped is the kernel's rule, read over this route's views (`HeaderRule`, LLP 1115.001 D11).
        guard let rule = HeaderRule(route: route, back: back, backIsPlatforms: backIsUIKits, projected: projected) else { return nil }
        let buttons = rule.items + rule.unseen
        let authored: [NodeView]
        let authoredBack: Bool
        if projected {
            let (roles, keptNodes) = Self.authoredNodes(for: rule)
            authored = keptNodes
            authoredBack = Self.hasVisibleAuthoredBack(roles: roles, authored: keptNodes, back: back)
        } else {
            authored = []
            authoredBack = false
        }
        self.authored = authored
        // In the authored tree: an element the bar lifted is still inside what keeps it.
        let projects = { (node: NodeView) in !authored.contains { Self.inside(node, $0) } }
        self.authoredBack = authoredBack
        let heading = rule.heading.flatMap { projects($0) ? $0 : nil }, titleProjects = heading != nil
        self.heading = heading
        #if os(tvOS)
        // tvOS's bar has no search field: none placed.
        let search: NodeView? = nil
        #else
        let search = rule.search.flatMap { projects($0) ? $0 : nil }
        #endif
        // `keeps` holds the tablist authored when it or a tab declares `springload` or a drag event handler (LLP 1094.002 D5)
        let segments = rule.segments.flatMap { projects($0) ? $0 : nil }
        let tap = rule.tap.flatMap { projects($0) ? $0 : nil }
        header = rule.header
        #if os(iOS)
        let family = routeFamily ? rule.header.authoredFontFamily : nil
        #else
        let family: Int? = nil
        #endif
        self.family = family
        // A heading of only white space names nothing (accname trims it);
        // UIKit would take it as a title and show a pair of quotes
        let text = heading?.drawnContent ?? ""
        title = text.unicodeScalars.allSatisfy(\.properties.isWhitespace) ? "" : text
        level = titleProjects ? rule.level : 0
        // The title decides first, with the buttons, readouts, search field
        // and tablist apart from it. What the author keeps in the page is not
        // the title's to read either.
        let readouts = rule.readouts.filter(projects)
        let apart = buttons + rule.readouts + [rule.search, rule.segments].compactMap { $0 } + authored
        let group = heading.flatMap { HeaderTitle(header: rule.header, heading: $0, tap: tap, apart: apart, kept: authored, family: family) }
        #if os(tvOS)
        // tvOS's bar has no item that focus passes by undimmed: none hosted.
        let dropButtons: [NodeView] = []
        let hosted: [NodeView] = []
        #else
        // The readouts (D1) and the bar buttons that declare `drop`
        // (LLP 1094.002 D5) are the bar's hosted items, so that a drag over
        // one hit-tests to its authored `NodeView`; every other button is
        // UIKit's own item, drawn from its symbol and words.
        let dropButtons = (rule.leading + rule.trailing).filter { node in
            projects(node) && !readouts.contains(where: { $0 === node }) && node.handlers.contains("drop")
        }
        let hosted = readouts + dropButtons
        #endif
        self.hosted = hosted
        let hostedSet = Set(hosted.map(ObjectIdentifier.init))
        let item = { (node: NodeView) -> Item? in
            if hostedSet.contains(ObjectIdentifier(node)) {
                return Item(node, hosted: true, actionable: !readouts.contains(where: { $0 === node }))
            }
            guard !rule.hosted.contains(where: { $0 === node }) else { return nil }
            return Item(node, hosted: false, actionable: true)
        }
        leading = rule.leading.filter(projects).compactMap(item)
        trailing = rule.trailing.filter(projects).compactMap(item)
        unseen = rule.unseen.filter(projects)
        self.search = search
        self.segments = segments
        self.group = group
        let tablist = segments.flatMap { HeaderShape.titleTabs($0).isEmpty ? nil : $0 }
        // The title's pressable wrapper goes with the title it holds, unless
        // it holds an opted-out node, which stays where it is.
        let wrapper = titleProjects ? tap.flatMap { tap in authored.contains { Self.inside($0, tap) } ? nil : tap } : nil
        let hostedIds = Set(hosted.map(ObjectIdentifier.init))
        placed = ([rule.heading].compactMap { $0 } + buttons.filter { !hostedIds.contains(ObjectIdentifier($0)) } + [search, tablist, wrapper].compactMap { $0 }
                  + (HeaderShape.presented(group, segments: segments)?.placed ?? [])).filter(projects)
    }

    private static let dragEvents: Set<String> = ["drop", "dragenter", "dragover", "dragleave"]

    private static func isInteractiveSegments(_ seg: NodeView) -> Bool {
        guard !seg.hiddenWhole else { return false }
        let tabs = HeaderShape.titleTabs(seg)
        return (!seg.cssVisibilityHidden && (seg.props["springload"] != nil || !seg.handlers.isDisjoint(with: dragEvents)))
            || tabs.contains { !$0.hiddenWhole && !$0.cssVisibilityHidden && ($0.props["springload"] != nil || !$0.handlers.isDisjoint(with: dragEvents)) }
    }

    /// The roles `rule` assigns and the elements that stay authored in the header
    /// (`appearance: none`, or an interactive tablist that declares `springload` or drag handlers).
    private static func authoredNodes(for rule: HeaderRule) -> (roles: [NodeView], authored: [NodeView]) {
        // Every role the header rule assigns can remain authored. In
        // particular the title's tap target is not one of its bar items.
        let buttons = rule.items + rule.unseen
        let roles = buttons + rule.hosted + [rule.heading, rule.tap, rule.search, rule.segments].compactMap { $0 }
        let interactiveSegments = rule.segments.map(isInteractiveSegments) ?? false
        let keeps = { (node: NodeView) in
            (node.wrote("appearance") && node.style["appearance"]?.string == "none")
                || (interactiveSegments && node === rule.segments)
        }
        // Any other element its author keeps (a text, a box) stays in the page
        // too, and is not the title's: the outermost such in the header,
        // outside the bar's own parts (a tab that keeps its look is still
        // the tablist's).
        let parts = buttons + rule.hosted + [rule.heading, rule.search, rule.segments].compactMap { $0 }
        func kept(in node: NodeView) -> [NodeView] {
            Item.shown(node).flatMap { child -> [NodeView] in
                if parts.contains(where: { $0 === child }) { return [] }
                return keeps(child) ? [child] : kept(in: child)
            }
        }
        let authored = roles.filter(keeps) + kept(in: rule.header).filter { node in !roles.contains { $0 === node } }
        return (roles, authored)
    }

    private static func holdsShownHeading(_ node: NodeView) -> Bool {
        for child in node.authoredChildNodes {
            guard child.style["display"]?.string != "none",
                  child.props["popover"] == nil,
                  child.props["semanticTag"] != "dialog" else { continue }
            if child.isHeading || holdsShownHeading(child) { return true }
        }
        return false
    }

    /// Mirrors `kernel/src/bars.rs` `Walk::walk` role boundaries when `<header>` opts out
    /// as a whole or `HeaderRule` returns `nil` (for example, multiple headings): omits
    /// `appearance: none` search/tablist nodes from bar roles, assigns only the first non-kept
    /// tablist and first heading-wrapping `tap`, never descends into leaf roles, and ignores
    /// non-role text/box nodes so heading-count or header-appearance edits never flip `authoredBack`.
    private static func containsAuthoredNamedBack(
        _ node: NodeView,
        named back: String,
        headerOptedOut: Bool,
        descendantOptedOut: Bool,
        seenSearch: inout Bool,
        seenSegments: inout Bool,
        seenTap: inout Bool
    ) -> Bool {
        for child in node.authoredChildNodes {
            let f = HeaderRule.facts(child, back: back)
            guard f & (HeaderRule.Fact.hidden | HeaderRule.Fact.layer) == 0 else { continue }
            let childDescendantOptedOut = descendantOptedOut || (f & HeaderRule.Fact.authored != 0)
            let childOptedOut = headerOptedOut || childDescendantOptedOut
            let isVisibleBack = (f & HeaderRule.Fact.back != 0) && !child.hiddenWhole
            if f & HeaderRule.Fact.heading != 0 {
                if childOptedOut && isVisibleBack { return true }
                continue
            }
            if f & HeaderRule.Fact.search != 0 {
                if !childDescendantOptedOut && !seenSearch {
                    seenSearch = true
                    if headerOptedOut && isVisibleBack { return true }
                }
                continue
            }
            if f & HeaderRule.Fact.tablist != 0 {
                if !childDescendantOptedOut && !seenSegments {
                    seenSegments = true
                    if (headerOptedOut || isInteractiveSegments(child)) && isVisibleBack { return true }
                }
                continue
            }
            let hasPress = f & HeaderRule.Fact.press != 0
            let hasCommands = f & HeaderRule.Fact.commands != 0
            let hasHrefButton = (f & HeaderRule.Fact.button != 0) && (f & HeaderRule.Fact.href != 0)
            let isDisabledButton = f & HeaderRule.Fact.disabled != 0
            let isStatus = f & HeaderRule.Fact.status != 0
            var cachedHasHeading: Bool?
            func hasHeading() -> Bool {
                if let cached = cachedHasHeading { return cached }
                let value = holdsShownHeading(child)
                cachedHasHeading = value
                return value
            }
            if hasPress || hasCommands || (hasHrefButton && !hasHeading()) || (isDisabledButton && !hasHeading()) {
                if !seenTap && hasPress && hasHeading() {
                    seenTap = true
                    if childOptedOut && isVisibleBack { return true }
                    if containsAuthoredNamedBack(child, named: back, headerOptedOut: headerOptedOut,
                                                 descendantOptedOut: childDescendantOptedOut,
                                                 seenSearch: &seenSearch, seenSegments: &seenSegments, seenTap: &seenTap) { return true }
                } else if childOptedOut && isVisibleBack {
                    return true
                }
                continue
            }
            if isStatus && !hasHeading() {
                if childOptedOut && isVisibleBack { return true }
                continue
            }
            if containsAuthoredNamedBack(child, named: back, headerOptedOut: headerOptedOut,
                                         descendantOptedOut: childDescendantOptedOut,
                                         seenSearch: &seenSearch, seenSegments: &seenSegments, seenTap: &seenTap) { return true }
        }
        return false
    }

    private static func hasVisibleAuthoredBack(
        roles: [NodeView],
        authored: [NodeView],
        back: String?
    ) -> Bool {
        guard let back else { return false }
        return roles.contains { node in
            node.props["id"] == back
                && !node.hiddenWhole
                && authored.contains { Self.inside(node, $0) }
        }
    }

    /// Whether `route`'s header keeps the named Back control authored, evaluated
    /// independently of `navigationBar="none"` and `navigationHatch` `showsBar` so
    /// hidden-to-shown transitions never flap `canGoBack` or `hidesBackButton`.
    /// Runs `HeaderRule` first on headers it recognizes so visibility flips use the
    /// exact same role/subtree rules as `HeaderShape.init`, falling back to a direct
    /// opt-out scan only when `<header>` opts out as a whole or `HeaderRule` returns nil.
    static func hasAuthoredBack(of route: NodeView, back: String?, backIsUIKits: Bool) -> Bool {
        guard let back = NavigationBack.name(back),
              let header = route.childNodes.first,
              header.props["semanticTag"] == "header",
              header.style["display"]?.string != "none" else { return false }
        let optedOutHeader = HeaderRule.keepsAuthoredHeader(route)
        if !optedOutHeader,
           let rule = HeaderRule(route: route, back: back, backIsPlatforms: backIsUIKits, projected: false) {
            let (roles, authored) = Self.authoredNodes(for: rule)
            return Self.hasVisibleAuthoredBack(roles: roles, authored: authored, back: back)
        }
        var seenSearch = false
        var seenSegments = false
        var seenTap = false
        return containsAuthoredNamedBack(header, named: back, headerOptedOut: optedOutHeader,
                                         descendantOptedOut: false,
                                         seenSearch: &seenSearch, seenSegments: &seenSegments, seenTap: &seenTap)
    }

    /// Whether `node` is `box` or inside it in the authored tree, where an
    /// element the bar lifted is still in its parent (LLP 1141.004 D3).
    static func inside(_ node: NodeView, _ box: NodeView) -> Bool {
        node.presenter?.logicalAncestry(of: node).contains { $0 === box } ?? node.isDescendant(of: box)
    }

    /// The tabs of a header's tablist the segmented title shows (§9.8).
    static func titleTabs(_ list: NodeView) -> [NodeView] {
        list.container.subviews.compactMap { $0 as? NodeView }.filter {
            $0.isButton && $0.props["accessibilityRole"] == "tab" && $0.handlers.contains("press")
        }
    }

    static func == (a: HeaderShape, b: HeaderShape) -> Bool {
        a.header === b.header && a.family == b.family && a.authoredBack == b.authoredBack && a.title == b.title && a.level == b.level && a.leading == b.leading && a.trailing == b.trailing && a.search === b.search && a.segments === b.segments && a.group == b.group && a.authored.map(\.id) == b.authored.map(\.id) && a.hosted.map(\.id) == b.hosted.map(\.id)
    }
}

#endif
