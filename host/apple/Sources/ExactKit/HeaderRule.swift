// @ref LLP 1115.001 D11 — what is header-shaped is one rule every host reads:
// the kernel's (`kernel/src/bars.rs`), which the Android host reads from the
// kernel's own tree to make Material's top app bar. The Apple hosts read the
// same rule over their own views: UIKit's navigation bar is made from it
// (`HeaderShape`, NavigationBarIOS.swift), and the Mac's title bar and
// toolbar (LLP 1115.002 D2, HeaderMac.swift). The views mirror that tree, and
// a query of the kernel would not serve here: a presenter fed a batch by hand
// (the tests') has no kernel behind it, and the bar is projected several
// times a batch. So the views' facts are handed to the rule as words
// (`exact_header_shape`), and it answers by their places in them.
import CExact
#if canImport(AppKit)
import AppKit
#else
import UIKit
#endif

/// A route's header as the shared rule reads it: its heading and level (none
/// for a header of buttons alone, whose bar has no title), its
/// items before and after the heading (buttons and readouts, LLP 1141.004
/// D1), its buttons with the stack's Back control, those `visibility` hides
/// whole apart from them (`unseen`), its search field, its tablist
/// and the pressable around the heading. Each platform's bar is made from it.
package struct HeaderRule {
    package let header: NodeView, heading: NodeView?
    package let level: Int
    package let leading: [NodeView], trailing: [NodeView], items: [NodeView], unseen: [NodeView]
    package let search: NodeView?, segments: NodeView?, tap: NodeView?

    /// The hosted elements among the leading and trailing items, which
    /// nothing presses as a whole and the bar shows as written: the readouts
    /// (LLP 1141.004 D1).
    package var hosted: [NodeView] { (leading + trailing).filter { node in !items.contains { $0 === node } } }
    /// The readouts among them (`role="status"`, LLP 1075.003 §9.15).
    package var readouts: [NodeView] { hosted.filter { $0.props["accessibilityRole"] == "status" } }

    /// The nodes handed to the shared rule, in all: what a projection walks,
    /// which the tests pin (a feed's rows are never among them).
    nonisolated(unsafe) static var walked = 0

    /// The route's first child is a shown `header` whose author wrote
    /// `appearance: none` (LLP 1075.003 §9.10): the rule makes no bar of it
    /// (`fact::AUTHORED`), and on iOS a pushed route with one gets no bar
    /// of the system Back alone either, since the author drew their own.
    package static func keepsAuthoredHeader(_ route: NodeView) -> Bool {
        guard let header = route.childNodes.first,
              header.props["semanticTag"] == "header", header.style["display"]?.string != "none" else { return false }
        return header.wrote("appearance") && header.style["appearance"]?.string == "none"
    }

    /// Named bit flags matching `exact_kernel::bars::fact` so Swift fallback walks share `facts(_:back:)`.
    package enum Fact {
        package static let heading: UInt32 = 1
        package static let search: UInt32 = 1 << 1
        package static let tablist: UInt32 = 1 << 2
        package static let press: UInt32 = 1 << 3
        package static let commands: UInt32 = 1 << 4
        package static let back: UInt32 = 1 << 5
        package static let header: UInt32 = 1 << 6
        package static let hidden: UInt32 = 1 << 7
        package static let noBar: UInt32 = 1 << 8
        package static let authored: UInt32 = 1 << 9
        package static let status: UInt32 = 1 << 10
        package static let layer: UInt32 = 1 << 11
        package static let disabled: UInt32 = 1 << 12
        package static let nav: UInt32 = 1 << 13
        package static let link: UInt32 = 1 << 14
        package static let box: UInt32 = 1 << 15
        package static let button: UInt32 = 1 << 19
        package static let href: UInt32 = 1 << 20
        package static let unseen: UInt32 = 1 << 21
    }

    /// What the rule asks of a node (`exact_kernel::bars::fact`).
    package static func facts(_ node: NodeView, back: String?) -> UInt32 {
        var facts: UInt32 = 0
        if node.isHeading { facts |= Fact.heading | UInt32(node.headingLevel ?? 0) << 16 }
        if node.kind == "input", node.props["type"] == "search" { facts |= Fact.search }
        if node.props["accessibilityRole"] == "tablist" { facts |= Fact.tablist }
        // An `href` or `role="link"` (`fact::LINK`): a link the bar's item follows.
        if node.props["href"] != nil || node.props["accessibilityRole"] == "link" { facts |= Fact.link }
        // An `href` that is not empty (`fact::HREF`): what the item follows.
        if node.props["href"]?.isEmpty == false { facts |= Fact.href }
        if node.props["accessibilityRole"] == "status" { facts |= Fact.status }
        if node.props["semanticTag"] == "nav" { facts |= Fact.nav }
        if node.props["popover"] != nil || node.props["semanticTag"] == "dialog" { facts |= Fact.layer }
        if node.handlers.contains("press") { facts |= Fact.press }
        // A disabled button, native or bare: a dimmed bar item, pressed or not, never the title's tap.
        let button = node.kind == "button" || (node.kind == "control" && node.props["type"] == "button")
        if button && node.props["accessibilityRole"] == "button" && node.disabled { facts |= Fact.disabled }
        // A button, pressed or not, which is never hosted (`fact::BUTTON`).
        if button { facts |= Fact.button }
        // A button that opens a popover or a dialog, or closes a dialog (`fact::COMMANDS`).
        if let invocation = node.presenter?.invocation(of: node), invocation.opens || invocation.action == .close { facts |= Fact.commands }
        if let back = NavigationBack.name(back), node.props["id"] == back { facts |= Fact.back }
        if node.props["semanticTag"] == "header" { facts |= Fact.header }
        // A plain box, which shows nothing of its own (`fact::BOX`).
        if node.kind == "view" { facts |= Fact.box }
        if node.style["display"]?.string == "none" { facts |= Fact.hidden }
        // A button `visibility` hides with all it holds (`fact::UNSEEN`): no item in the bar.
        if (button || facts & (Fact.press | Fact.commands) != 0), facts & Fact.hidden == 0, node.hiddenWhole { facts |= Fact.unseen }
        // Written, never implied (LLP 1075.003 §9.10): a header that says it keeps its authored bar, a search field or a
        // tablist kept in the page (`fact::AUTHORED`).
        if node.wrote("appearance"), node.style["appearance"]?.string == "none" { facts |= Fact.authored }
        return facts
    }

    /// `back` names the stack's Back control, which the platform's own Back
    /// stands for where there is one (`backIsPlatforms`: UIKit's back
    /// button, the Mac toolbar's Back). `projected`: the header the route's
    /// bar is made from, so none for a route that says
    /// `navigationBar="none"` or a header hidden as authored.
    package init?(route: NodeView, back: String?, backIsPlatforms: Bool, projected: Bool) {
        // The rule makes a bar only of a first child that is a `header`
        // (`exact_kernel::bars::header_shape`); any other is answered here,
        // before walking it: a route whose first child is its feed would
        // hand every row's facts over at each projection, several a batch.
        guard let first = route.childNodes.first,
              first.props["semanticTag"] == "header" else { return nil }
        // The route, then its first child's subtree, in preorder: two words
        // a node, its facts and the count of its children.
        var nodes: [NodeView] = [route], words: [UInt32] = [route.props["navigationBar"] == "none" ? Fact.noBar : 0, 1]
        func add(_ node: NodeView) {
            let children = node.authoredChildNodes
            nodes.append(node)
            Self.walked += 1
            words.append(Self.facts(node, back: back))
            words.append(UInt32(children.count))
            for child in children { add(child) }
        }
        add(first)
        var out = [UInt32](repeating: 0, count: 10 + 2 * nodes.count)
        let flags: UInt32 = (backIsPlatforms ? 1 : 0) | (projected ? 2 : 0)
        let count = Int(exact_header_shape(words, words.count, flags, &out, out.count))
        guard count >= 10 else { return nil }
        let node = { (place: UInt32) in nodes[Int(place)] }
        let optional = { (place: UInt32) in place == 0 ? nil : nodes[Int(place) - 1] }
        header = node(out[0])
        heading = optional(out[1])
        level = Int(out[2])
        tap = optional(out[3])
        search = optional(out[4])
        segments = optional(out[5])
        let trailingStart = 10 + Int(out[6])
        let itemsStart = trailingStart + Int(out[7])
        let unseenStart = itemsStart + Int(out[8])
        leading = out[10..<trailingStart].map(node)
        trailing = out[trailingStart..<itemsStart].map(node)
        items = out[itemsStart..<unseenStart].map(node)
        unseen = out[unseenStart..<unseenStart + Int(out[9])].map(node)
    }
}

extension NodeView {
    /// The children a reader of the header finds: `childNodes`, with a child
    /// the navigation lifted out of this node (a bar's hosted item, LLP
    /// 1141.004 D3) at its place among them.
    package var authoredChildNodes: [NodeView] {
        #if os(iOS) || os(tvOS)
        if let ids = presenter?.navigation.lifted?.recordedIDs(of: self) { return NodeView.committed(ids.compactMap { presenter?.views[$0] }) }
        #endif
        return childNodes
    }

    package var authoredFontFamily: Int? { wrote("font_family") ? Int(number("font_family")) : nil }

    /// The platform's title font `base` with the typography the author
    /// wrote on this heading in its place: `font-family`, `font-weight`,
    /// `font-style` and, where `sized`, `font-size` (LLP 1115 §2, "what the
    /// author writes wins"). A row the author left unsaid stays `base`'s, so
    /// a family alone keeps the title's size and weight. Nil when the author
    /// wrote none of them: the title keeps the platform's own font. A written
    /// size is the kernel's number, with Dynamic Type already applied.
    package func authoredTitleFont(over base: PlatformFont, sized: Bool = true) -> PlatformFont? {
        let size = sized && wrote("font_size"), weight = wrote("font_weight"), family = wrote("font_family"), slant = wrote("font_style")
        guard size || weight || family || slant, let engine = text else { return nil }
        return engine.font(size: size ? number("font_size", base.pointSize) : base.pointSize,
                           weight: weight ? min(1000, Int(number("font_weight", 400))) : TextEngine.cssWeight(of: base) ?? 400,
                           family: family ? Int(number("font_family")) : 0,
                           italic: slant && style["font_style"]?.string == "italic")
    }
}
