// The shape of a confirmation (LLP 1115 D6, by Apple's HIG), shared by the
// hosts that present one natively: UIKit's alert (`IOS/MenusIOS.swift`) and
// AppKit's (`Mac/AlertsMac.swift`, LLP 1115.000 D7.6). An `alertdialog`'s
// rows are its text, its actions (buttons with a `press` that also close it)
// and its cancel (a button that only closes it).
//
// What counts as an alert is one rule, the kernel's
// (`exact_kernel::confirmation`): lowering reads it to imply an alert's
// `closedby` (LLP 1115.000 D13.4: an alert has no outside), the Linux host to
// draw Android's, and these hosts ask it here, so the three cannot drift. The
// counting of rows stays each host's, since each reads its own tree.
import CExact
import Foundation

enum ConfirmationShape {
    /// The alert shape: explanatory text, and one cancel with at most three
    /// buttons in all, or two actions and no cancel. Anything else is a
    /// chooser (a menu or action sheet) or stays as authored.
    static func isAlert(texts: Int, actions: Int, cancels: Int) -> Bool {
        exact_confirmation_is_alert(UInt32(max(0, texts)), UInt32(max(0, actions)), UInt32(max(0, cancels))) != 0
    }

    /// An alert's words: its title is the `aria-label` ("Remove Book?"),
    /// else its first line; its message is the rest, a line each.
    static func alertText(label: String?, lines: [String]) -> (title: String?, message: String?) {
        var title = label, rest = lines
        if title == nil, !rest.isEmpty { title = rest.removeFirst() }
        return (title, rest.isEmpty ? nil : rest.joined(separator: "\n"))
    }
}

extension NodeView {
    /// A confirmation's rows: its children, read through the `message` box
    /// of texts and the `actions` box of buttons the compiler groups an
    /// alert into (`alertPart`, contract/lower/src/alert_parts.rs) so a host
    /// that draws it can scroll its message. A box holding anything else
    /// stays a row of its own, which no confirmation's shape admits.
    var confirmationRows: [NodeView] {
        childNodes.flatMap { row -> [NodeView] in
            let rows = row.childNodes
            switch (row.kind, row.props["alertPart"]) {
            case ("view", "message") where rows.allSatisfy({ $0.kind == "text" }): return rows
            case ("view", "actions") where rows.allSatisfy(\.isButton): return rows
            default: return [row]
            }
        }
    }

    /// A prompt's text field (a rename's): an `input` that edits one line of
    /// text, which the alert shows as its own field
    /// (`UIAlertController.addTextField`, `NSAlert`'s accessory view) and
    /// which counts with its text in the alert shape, as lowering counts it.
    var isPromptField: Bool {
        kind == "input" && ["text", "password", "email", "url", "search", "tel", "number"].contains(props["type"] ?? "text")
    }

    /// HTML's close request (Escape, Back, a light dismissal) fires `cancel`
    /// at a modal dialog, then the `close` that follows, queued after it. A
    /// page's `close()` and its buttons' `command="close"` fire `close` alone.
    /// A native alert has gone by the time this fires: it cannot keep the
    /// dialog open.
    func queueDialogCancel() {
        guard props["semanticTag"] == "dialog", handlers.contains("cancel") else { return }
        let id = self.id
        #if os(iOS) || os(tvOS)
        let incarnation = self.incarnation
        guard incarnation != 0 else { return }
        #endif
        DispatchQueue.main.async { [weak self, weak presenter] in
            guard let self, let presenter, self.id == id, presenter.views[id] === self, self.superview != nil else { return }
            #if os(iOS) || os(tvOS)
            guard self.incarnation == incarnation else { return }
            #endif
            presenter.onCancel?(id)
        }
    }

    /// HTML queues `close` after restoring focus; app code may open it again.
    package func queueDialogClose() {
        guard props["semanticTag"] == "dialog", handlers.contains("close") else { return }
        let id = self.id
        #if os(iOS) || os(tvOS)
        let incarnation = self.incarnation
        guard incarnation != 0 else { return }
        #endif
        DispatchQueue.main.async { [weak self, weak presenter] in
            guard let self, let presenter, self.id == id, presenter.views[id] === self, self.superview != nil else { return }
            #if os(iOS) || os(tvOS)
            guard self.incarnation == incarnation else { return }
            #endif
            presenter.onClose?(id)
        }
    }
}

extension Presenter {
    /// Dispatches `cancel` synchronously at `dialog` before dismissal and returns
    /// whether the handler called `preventDefault()`.
    package func cancelDialog(_ dialog: NodeView) -> Bool {
        guard dialog.handlers.contains("cancel"), views[dialog.id] === dialog else { return false }
        let outer = defaultPrevented
        defaultPrevented = false
        defer { defaultPrevented = outer }
        onCancel?(dialog.id)
        return defaultPrevented
    }
}
