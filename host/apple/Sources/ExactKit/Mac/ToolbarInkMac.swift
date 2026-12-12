#if os(macOS)
import AppKit

private final class ToolbarInkButtonCell: NSButtonCell {
    override func accessibilityAttributeValue(_ attribute: NSAccessibility.Attribute) -> Any? {
        if let button = controlView as? ToolbarInkButton,
           let spoken = button.spokenLabel, spoken != button.title,
           attribute == .title || attribute == .description {
            return spoken
        }
        return super.accessibilityAttributeValue(attribute)
    }
}

private final class ToolbarInkButton: NSButton {
    override class var cellClass: AnyClass? { get { ToolbarInkButtonCell.self } set {} }
    var spokenLabel: String?
    override func accessibilityTitle() -> String? {
        if let spokenLabel, spokenLabel != title { return spokenLabel }
        return super.accessibilityTitle()
    }
}

/// Authored toolbar ink uses a native button in the item's public view slot.
final class ToolbarInkMac {
    func button(_ item: NSToolbarItem, node: NodeView, face: ButtonFace?, painted: Bool, enabled: Bool, target: AnyObject, action: Selector) {
        let title = face?.rows.title["text_color"] ?? (node.wrote("text_color") ? node.style["text_color"] : nil)
        let symbol = face?.rows.symbol["tint_color"]
        let titleInk = title?.cgColor(dark: node.drawsDark).flatMap(NSColor.init(cgColor:))
        let symbolInk = symbol?.cgColor(dark: node.drawsDark).flatMap(NSColor.init(cgColor:))
        guard !painted && (titleInk != nil || symbolInk != nil) else {
            if item.view != nil {
                let title = item.title, image = item.image, target = item.target, action = item.action
                item.view = nil
                item.title = title; item.image = image; item.target = target; item.action = action
            }
            return
        }
        let button = (item.view as? ToolbarInkButton) ?? ToolbarInkButton(title: "", target: target, action: action)
        button.tag = Int(node.id)
        button.bezelStyle = .texturedRounded
        button.isBordered = item.isBordered
        button.title = face?.title ?? item.title
        button.image = (face?.symbol.map(FaceSymbol.isOriginal) == true ? nil : symbolInk).flatMap { ink in item.image.map { FaceSymbol.tinted($0, ink) } } ?? item.image
        button.imagePosition = button.title.isEmpty ? .imageOnly : button.image == nil ? .noImage : .imageLeading
        button.contentTintColor = titleInk
        button.attributedTitle = NSAttributedString(string: button.title,
            attributes: titleInk.map { [.foregroundColor: $0] } ?? [:])
        button.isEnabled = enabled
        let spoken = WindowToolbarHost.spokenLabel(of: node, face: face)
        button.spokenLabel = spoken
        button.setAccessibilityLabel(spoken)
        button.sizeToFit()
        item.view = button
    }
}
#endif
