// HTML maxlength counts UTF-16, applies to user edits, and leaves authored values alone.
import Foundation

package enum TextInputLimit {
    /// HTML Living Standard §4.10.5's known `<input>` `type` keywords; any absent
    /// or unrecognized value falls back to `"text"`.
    private static let knownTypes: Set<String> = [
        "hidden", "text", "search", "tel", "url", "email", "password",
        "date", "month", "week", "time", "datetime-local",
        "number", "range", "color", "checkbox", "radio", "file",
        "submit", "image", "reset", "button",
    ]

    package static func resolvedType(_ props: [String: String]) -> String {
        guard let raw = props["type"]?.lowercased(), knownTypes.contains(raw) else { return "text" }
        return raw
    }

    package static func isTextEntry(_ props: [String: String]) -> Bool {
        ["text", "search", "url", "tel", "email", "password"].contains(resolvedType(props))
    }

    package static func isPlainText(_ props: [String: String]) -> Bool {
        ["text", "search", "url", "tel", "email"].contains(resolvedType(props))
    }

    package static func hasSelectionAPI(_ props: [String: String]) -> Bool {
        ["text", "search", "url", "tel", "password"].contains(resolvedType(props))
    }

    static func maximum(_ props: [String: String]) -> Int? {
        guard props["semanticTag"] == "textarea" || isTextEntry(props),
              let value = props["maxlength"].flatMap(Int.init), value >= 0 else { return nil }
        return value
    }
    static package func prefix(_ text: String, props: [String: String]) -> String {
        guard let maximum = maximum(props) else { return text }
        var length = 0, result = ""
        for scalar in text.unicodeScalars {
            length += scalar.utf16.count
            if length > maximum { break }
            result.unicodeScalars.append(scalar)
        }
        return result
    }
    static func allows(length old: Int, replacing removed: Int, with inserted: Int, props: [String: String]) -> Bool {
        assert(removed >= 0 && removed <= old && inserted >= 0)
        guard let maximum = maximum(props) else { return true }
        let next = old - removed + inserted
        return next <= maximum || next <= old
    }
    package static func allows(_ text: String, range: NSRange, replacement: String, props: [String: String]) -> Bool {
        allows(length: text.utf16.count, replacing: range.length, with: replacement.utf16.count, props: props)
    }
    static func allows(length old: Int, rewrite: MarkupRewrite, props: [String: String]) -> Bool {
        let removed = rewrite.edits.reduce(0) { $0 + $1.range.length }
        let inserted = rewrite.edits.reduce(0) { $0 + $1.text.utf16.count }
        return allows(length: old, replacing: removed, with: inserted, props: props)
    }
}

#if os(macOS)
import AppKit

/// AppKit's field editor consults its formatter before accepting typed/pasted text.
final class TextInputFormatter: Formatter {
    weak var owner: NodeView?
    init(_ owner: NodeView) { self.owner = owner; super.init() }
    required init?(coder: NSCoder) { super.init(coder: coder) }
    override func string(for obj: Any?) -> String? { obj as? String }
    // The formatter otherwise turns attributedStringValue back into plain
    // text, dropping the native field's authored kern (LLP 1104 D3) and any
    // field's text-decoration attributes.
    override func attributedString(for obj: Any, withDefaultAttributes attrs: [NSAttributedString.Key: Any]? = nil) -> NSAttributedString? {
        guard let owner, owner.pageField == nil, let value = string(for: obj) else { return nil }
        guard owner.isNativeTextControl || !owner.fieldDecorationAttributes(currentColor: owner.fieldInk).isEmpty else { return nil }
        return NSAttributedString(string: value, attributes: (attrs ?? [:]).merging(owner.fieldTextAttributes) { _, authored in authored })
    }
    override func getObjectValue(_ obj: AutoreleasingUnsafeMutablePointer<AnyObject?>?, for string: String, errorDescription error: AutoreleasingUnsafeMutablePointer<NSString?>?) -> Bool {
        obj?.pointee = string as NSString; return true
    }
    /// As `TextInputLimit.allows`: an edit that does not grow the editor's
    /// own string past `maxlength` goes ahead, whatever the `value` prop says.
    override func isPartialStringValid(_ partialStringPtr: AutoreleasingUnsafeMutablePointer<NSString>, proposedSelectedRange proposedSelRangePtr: NSRangePointer?, originalString origString: String, originalSelectedRange origSelRange: NSRange, errorDescription error: AutoreleasingUnsafeMutablePointer<NSString?>?) -> Bool {
        guard let owner, owner.presenter?.fieldSelections.replacing.contains(owner.id) != true,
              let maximum = TextInputLimit.maximum(owner.props) else { return true }
        let next = partialStringPtr.pointee.length
        return next <= maximum || next <= origString.utf16.count
    }
}
#endif
