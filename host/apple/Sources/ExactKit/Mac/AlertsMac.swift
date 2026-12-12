// A confirmation in the alert shape on AppKit (LLP 1115.000 D7.6; LLP 1115
// D6's Mac half): an `alertdialog` — a `dialog` shown by `showModal` or its
// `command="show-modal"`, or a popover opened by its invoker — whose rows are
// text, one hide-only cancel and at most three buttons with it
// (`ConfirmationShape`, the rule iOS's alert follows) is `NSAlert`, a sheet
// on its window; a prompt's text fields are its accessory view. Its title is the `aria-label`, else its first line, and its
// message the rest. Each authored button is an alert button: a destructive
// one says so (`hasDestructiveAction`), the cancel answers Escape, and the
// default (`defaultRow`: exactly one `filled`, non-destructive button)
// answers Return and is drawn so by AppKit; with none or several nothing is
// the default, as AppKit leaves a destructive alert. An alert whose one
// button is its cancel is AppKit's one-button alert: that button is the
// default, on Return, and Escape does nothing, as `NSAlert` does.
// A chosen button presses its authored button by view id once, on the turn
// after the sheet has ended, and only while the alert still showed what is
// there (as the chooser's menu does, ChooserMac.swift). Any other shape is
// no alert: a chooser is the `NSMenu`, and the rest is a sheet or a popover
// holding its own subtree (LLP 1115.002 D7; SheetsMac.swift,
// PopoversMac.swift). An alert has no outside (LLP 1115.000 D13.4): a click
// on the window behind the sheet does nothing and Escape presses the cancel,
// which is the `closedby` lowering implies for the shape, `closerequest`. So
// a `dialog` whose author wrote `closedby="any"` is not presented as one: it
// is the dialog's own sheet, which a click on the window behind it dismisses;
// and under `closedby="none"` the cancel is given no Escape. Asked for while
// a dialog is open, the alert is a sheet on that dialog's sheet (on the
// page's window AppKit would hold it back until the first had gone), and
// its rows are its own, not inert under the dialog beneath. The agent sees
// the same alert: a tap on an authored button presses the alert's button,
// and Return and Escape go to the sheet (AgentMac.swift).
#if os(macOS)
import AppKit

package final class AlertHost {
    private weak var presenter: Presenter?
    init(_ presenter: Presenter) { self.presenter = presenter }

    /// One of the alert's buttons as presented: the authored button, the
    /// title and enablement it showed, and whether it is the cancel.
    final class Row {
        package weak var node: NodeView?
        let title: String, cancel: Bool
        /// A prompt's follows its button as the fields are typed in (`sync`).
        var enabled: Bool
        init(_ node: NodeView, title: String, enabled: Bool, cancel: Bool) { self.node = node; self.title = title; self.enabled = enabled; self.cancel = cancel }
    }
    /// An alert while its sheet is up, kept until the sheet has ended.
    final class Presented {
        let alert = NSAlert()
        package weak var node: NodeView?
        weak var source: NodeView?
        /// A source element, whether an invoker or an explicit `source=`.
        let sourced: Bool
        let invoked: Bool
        /// Shown for its `popover`, not by `show-modal`, and its state when shown.
        let popover: Bool
        let popoverKind: PopoverKind?
        /// This presentation's rank in the session's top layer.
        let order: Int
        /// The dismissible stack a popover's alert joined, and its invoker there, by which the
        /// stacks' plans close it (`MenuHost.unentered`).
        let stack: PopoverStack?
        weak var invoker: NodeView?
        /// Shown from an invoker its own show hid (`MenuHost.showNow`), which while `spared` leaves it open
        /// (`MenuHost.invokerHolds`).
        let anchorless: Bool
        var spared: Bool
        weak var window: NSWindow?
        /// The native popover's window that was key as it opened, which is key again when it leaves.
        weak var keyPopover: NSWindow?
        let rows: [Row]
        /// A prompt's input, whose field the accessory view holds while the
        /// alert shows (`NodeView.lendFieldToAlert`).
        var fields: [NodeView] = []
        var widths: [NSLayoutConstraint] = []
        /// The default button's own target and action (NSAlert's), which a
        /// prompt's Return reaches after its input (`promptDefault`).
        var press: (target: AnyObject?, action: Selector?) = (nil, nil)
        /// The cancel's own target and action (NSAlert's), which `cancelPressed` forwards to.
        var cancelPress: (target: AnyObject?, action: Selector?) = (nil, nil)
        /// Ended by Escape or Command-period at its cancel, HTML's close
        /// request, which fires `cancel` before `close`. A click of the
        /// cancel is its authored `command="close"`, which fires `close` alone.
        var closeRequest = false
        /// `cancel` already ran synchronously ahead of dismissal.
        var cancelDispatched = false
        /// Which row Return presses, when one does.
        let defaultRow: Int?
        /// Ended by this host (a batch changed what it shows, `close(id)`, a
        /// reset), not by a button: nothing is pressed.
        var withdrawn = false
        init(node: NodeView, source: NodeView?, invoked: Bool, popover: Bool, stack: PopoverStack?, invoker: NodeView?,
             spared: Bool = false, order: Int, window: NSWindow, rows: [Row], defaultRow: Int?) {
            assert(popover || (stack == nil && invoker == nil), "only a popover alert joins a popover stack")
            assert(stack == nil || popover && node.popoverKind == .auto, "only an auto popover alert joins a dismissible stack")
            assert(!spared || (invoker != nil && source == nil), "only an anchorless invoked alert is spared")
            self.node = node; self.source = source; sourced = source != nil; self.window = window
            self.invoked = invoked; self.popover = popover; self.popoverKind = popover ? node.popoverKind : nil
            self.stack = stack; self.invoker = invoker; self.order = order
            anchorless = invoker != nil && source == nil; self.spared = spared
            self.rows = rows; self.defaultRow = defaultRow
        }
    }
    private(set) var presented: Presented?
    /// Top-layer orders of popover alert sheets currently ending via `unsheet`: an `NSPopover` beneath an
    /// ending sheet stays `.applicationDefined` until `endSheet` completes and focus settles.
    private var unsheeting: [Int] = []
    /// The alertdialog whose chosen button is being pressed, after its sheet has ended.
    private weak var answering: NodeView?
    /// Whether an active or ending alert sheet stands above top-layer rank `order`.
    func holdsPopoverBelow(_ order: Int) -> Bool {
        if let presented, presented.order > order { return true }
        return unsheeting.contains { $0 > order }
    }
    /// The alertdialog that is the top modal: the one presented, or being
    /// answered. Over an open dialog its rows are its own, not the dialog's
    /// to block (`DialogHost.blocks`). A modal opened over one ends its
    /// sheet (`MenuHost.closeOutside`).
    package var modal: NodeView? { presented?.node ?? answering }
    /// The sheet's window while an alert is up.
    var sheet: NSWindow? { presented?.alert.window }
    func isOpen(_ node: NodeView) -> Bool { presented?.node === node }
    /// Open as its app sees it: up, and not withdrawn with its sheet still to leave.
    func shows(_ node: NodeView) -> Bool { presented?.node === node && presented?.withdrawn == false }
    func isOpenAsPopover(_ node: NodeView) -> Bool { presented?.node === node && presented?.popover == true }

    private func closes(_ row: NodeView, _ pop: NodeView, popover: Bool) -> Bool {
        presenter?.invocation(of: row)?.closes(pop, modally: !popover) ?? false
    }
    /// Live, enabled, not inert, and not hidden by the page, though the
    /// alertdialog itself is hidden in place while the alert presents it.
    /// Inert by its own tree (an authored `inert`, a route's), not by the
    /// dialog that is open: the alert goes over that one, as `showModal()`
    /// puts a dialog over the modal before it (an alert over a sheet).
    private func choosable(_ row: NodeView, in pop: NodeView) -> Bool {
        guard let menus = presenter?.menus else { return false }
        let inert = sequence(first: row as NSView, next: { menus.parent(of: $0) }).contains { ($0 as? NodeView).map { $0.routeInert || $0.props["inert"] == "true" } ?? false }
        return menus.live(row) && !row.disabled && !inert && menus.shown(row, in: pop)
    }

    /// What the alert for an `alertdialog` shows: its words, its buttons in
    /// order (the actions, then the cancel), which are destructive, and
    /// which one Return presses.
    struct Plan {
        let title: String, message: String
        let rows: [Row]
        /// A prompt's text fields, in order.
        let fields: [NodeView]
        let destructive: [Bool]
        let defaultRow: Int?
    }
    /// The alert for `pop`, or nil for any shape but the alert's, which is
    /// presented as before.
    func plan(of pop: NodeView, popover: Bool) -> Plan? {
        guard let menus = presenter?.menus, pop.props["accessibilityRole"] == "alertdialog",
              pop.props["popover"] != nil || pop.props["semanticTag"] == "dialog",
              !popover || pop.popoverKind != .hint else { return nil }
        if pop.props["semanticTag"] == "dialog", pop.props["closedby"] == "any" { return nil }
        let children = pop.confirmationRows
        let actions = children.filter { $0.isButton && $0.handlers.contains("press") }
        let cancels = children.filter { $0.isButton && !$0.handlers.contains("press") && closes($0, pop, popover: popover) }
        let texts = children.filter { $0.kind == "text" }
        let fields = children.filter(\.isPromptField)
        // A prompt asks one thing, as lowering holds it to (rules/DEFERRED.md).
        guard fields.count <= 1, children.count == actions.count + cancels.count + texts.count + fields.count,
              actions.allSatisfy({ closes($0, pop, popover: popover) }),
              // A prompt's actions may all be disabled (Save, until a name is
              // typed) only when a cancel lets the user dismiss it. With no
              // action and no field it is the one-button alert, which tells.
              actions.isEmpty ? fields.isEmpty : (!fields.isEmpty && !cancels.isEmpty) || actions.contains(where: { choosable($0, in: pop) }) else { return nil }
        let lines = texts.map(menus.title(of:)).filter { !$0.isEmpty }
        // A prompt's fields count with its text: what it asks explains it.
        guard ConfirmationShape.isAlert(texts: lines.count + fields.count, actions: actions.count, cancels: cancels.count) else { return nil }
        let cancel = cancels.first, nodes = actions + cancels
        let rows = nodes.map { Row($0, title: menus.title(of: $0), enabled: $0 === cancel ? !$0.disabled : choosable($0, in: pop), cancel: $0 === cancel) }
        let destructive = nodes.map { $0.props["destructive"] == "true" }
        // Where the one filled button is the cancel the alert has no Return
        // default: AppKit gives a cancel Escape and never Return (its own
        // "Cancel", added first, has Escape alone), and a button has one key.
        // A prompt's Return is its first action that is not destructive, on
        // every host (iOS's field delegate, the web's Enter), even
        // while it is disabled: Return then does nothing until it enables.
        let emphasized = fields.isEmpty ? Self.defaultRow(filled: nodes.map { $0.face?.style == "filled" }, destructive: destructive)
            : actions.indices.first { !destructive[$0] }
        let words = ConfirmationShape.alertText(label: pop.props["accessibilityLabel"].flatMap { $0.isEmpty ? nil : $0 }, lines: lines)
        // A one-button alert's button is AppKit's OK: the default, on
        // Return and not Escape, as `NSAlert` makes its only button.
        return Plan(title: words.title ?? "", message: words.message ?? "", rows: rows, fields: fields, destructive: destructive,
                    defaultRow: actions.isEmpty ? 0 : emphasized.flatMap { rows[$0].cancel ? nil : $0 })
    }

    /// The row Return presses (LLP 1115.000 D7.3): the one `filled`,
    /// non-destructive button, when there is exactly one. Emphasis alone
    /// never picks among several, and a destructive button is never it.
    static func defaultRow(filled: [Bool], destructive: [Bool]) -> Int? {
        let candidates = filled.indices.filter { filled[$0] && !destructive[$0] }
        return candidates.count == 1 ? candidates[0] : nil
    }

    /// Present `pop` as the platform's alert when it has the alert's shape
    /// and its window can take a sheet; false leaves it to its other
    /// presentations.
    @discardableResult
    func present(_ pop: NodeView, from source: NodeView?, popover: Bool,
                 stack: PopoverStack? = nil, invoker: NodeView? = nil, spared: Bool = false) -> Bool {
        // On the sheet of the dialog that is open, when one is: AppKit keeps
        // a second sheet on the page's window waiting behind the first.
        guard let presenter, presented == nil, presenter.menus.live(pop), let front = presenter.frontWindow,
              front.attachedSheet == nil, let plan = plan(of: pop, popover: popover) else { return false }
        let menus = presenter.menus, rows = plan.rows
        if !popover { menus.closeOutside(pop) }
        guard presented == nil, menus.live(pop),
              let window = presenter.frontWindow, window.attachedSheet == nil else { return false }
        let owner = Presented(node: pop, source: source, invoked: source.map { menus.opens($0, pop) } ?? false,
                              popover: popover, stack: stack, invoker: invoker, spared: spared,
                              order: presenter.dialogs.nextTopLayerOrder(), window: window, rows: rows, defaultRow: plan.defaultRow)
        owner.keyPopover = menus.focusWindows.first(where: \.isKeyWindow)
        owner.alert.messageText = plan.title
        owner.alert.informativeText = plan.message
        for (index, row) in rows.enumerated() {
            row.node?.rejectNativeActiveProperties(on: "NSAlert button")
            let button = owner.alert.addButton(withTitle: row.title)
            button.isEnabled = row.enabled
            button.hasDestructiveAction = plan.destructive[index]
            // AppKit makes the first button the default and gives Escape to
            // one titled "Cancel": here the author's emphasis says which is
            // the default, and the authored cancel is the cancel, whatever
            // its title (`syncEscape`). (The Return button is the window's
            // default button cell; AppKit holds its key equivalent while the
            // sheet is key.)
            button.keyEquivalent = index == owner.defaultRow ? "\r" : ""
            if index == Self.cancelRow(owner) {
                owner.cancelPress = (button.target, button.action)
                button.target = self
                button.action = #selector(cancelPressed(_:))
            }
            button.setAccessibilityIdentifier(row.node?.props["testId"])
            // A prompt's Return goes through its input first (`promptDefault`).
            if index == owner.defaultRow, !plan.fields.isEmpty {
                owner.press = (button.target, button.action)
                button.target = self
                button.action = #selector(promptDefault(_:))
            }
        }
        syncEscape(owner)
        prompt(owner, plan.fields)
        presented = owner
        menus.modalChanged()
        presenter.popoverEvents.changed(pop, open: true)
        // In its turn among AppKit's sheet calls (LLP 1115.002 D7.5): a batch being applied commits first, and
        // by then the alert may be withdrawn or its window taken.
        SheetTransitions.perform { [weak self, weak owner] in
            guard let self, let owner, presented === owner, !owner.withdrawn else { return }
            guard let window = owner.window, presenter.hosts(window), window.attachedSheet == nil else {
                return withdraw(owner)
            }
            SheetTransitions.animate {
                owner.alert.beginSheetModal(for: window) { [weak self, owner] response in
                    // Off the window now, before the press's batch (Apple's own
                    // advice for work in this handler).
                    let wasKey = owner.alert.window.isKeyWindow
                    owner.alert.window.orderOut(nil)
                    self?.ended(owner, response, wasKey: wasKey)
                }
            }
            presenter.shortcuts.sync()
        }
        return true
    }

    /// The sheet ended. A button of it presses its authored button on the
    /// next turn, once, if the alert still showed what is there; the cancel
    /// has nothing to press, and a close request at it fires `cancel` at a
    /// modal dialog first. A popover hears none, as in HTML.
    private func ended(_ owner: Presented, _ response: NSApplication.ModalResponse, wasKey: Bool) {
        guard !owner.withdrawn else { return }
        // A field's `change` before the action's press, as a blur's before a click.
        endPrompt(owner)
        guard !owner.withdrawn, presented === owner else { return }
        if owner.popover, owner.stack != nil, let pop = owner.node {
            presenter?.menus.closeDependents(of: pop, restoreFocus: false)
        }
        guard !owner.withdrawn, presented === owner else { return }
        unpresent(owner, wasKey: wasKey)
        let index = response.rawValue - NSApplication.ModalResponse.alertFirstButtonReturn.rawValue
        defer { owner.node?.queueDialogClose() }
        guard owner.rows.indices.contains(index), valid(owner) else { return }
        let row = owner.rows[index]
        if row.cancel {
            if owner.closeRequest, !owner.popover, !owner.cancelDispatched { owner.node?.queueDialogCancel() }
            return
        }
        DispatchQueue.main.async { [weak self, owner] in
            guard let self, let presenter = self.presenter, self.valid(owner), row.enabled, let node = row.node, let pop = owner.node,
                  self.choosable(node, in: pop) else { return }
            self.answering = pop
            defer { self.answering = nil }
            presenter.press(node.id, fromNativeMenu: true)
        }
    }

    /// The alert still shows what is there: its alertdialog live, in this
    /// window and still of the alert's shape, its invoker (when it has one)
    /// still opening it, and each button live, in it, closing it, its title
    /// and enablement as presented.
    func valid(_ owner: Presented) -> Bool {
        guard let presenter, let pop = owner.node, presenter.menus.live(pop), presenter.hosts(owner.window),
              !owner.popover || pop.popoverKind == owner.popoverKind,
              let plan = plan(of: pop, popover: owner.popover),
              // A field the page swapped for another (an `if` over two inputs) is not the one shown.
              plan.fields.count == owner.fields.count, zip(plan.fields, owner.fields).allSatisfy({ $0 === $1 }) else { return false }
        if owner.sourced {
            guard let source = owner.source, presenter.menus.invokes(source, pop, requiringTarget: owner.invoked) else { return false }
        } else if owner.anchorless {
            guard let invoker = owner.invoker, presenter.menus.invokerHolds(invoker, spared: &owner.spared, stack: owner.stack) else { return false }
        }
        return owner.rows.allSatisfy { row in
            guard let node = row.node, presenter.menus.live(node), node.isDescendant(of: pop), closes(node, pop, popover: owner.popover),
                  presenter.menus.title(of: node) == row.title else { return false }
            return (row.cancel ? !node.disabled : choosable(node, in: pop)) == row.enabled
        }
    }

    /// End the sheet with nothing pressed: from here nothing it shows is pressed, and it leaves in its turn among
    /// AppKit's sheet calls (LLP 1115.002 D7.5).
    private func withdraw(_ owner: Presented) {
        if owner.popover, owner.stack != nil, !owner.withdrawn, let pop = owner.node {
            presenter?.menus.closeDependents(of: pop, restoreFocus: false)
        }
        guard presented === owner, !owner.withdrawn else { return }
        owner.withdrawn = true
        SheetTransitions.perform { [weak self, weak owner] in
            if let owner { self?.withdrawNow(owner) }
        }
    }

    /// The sheet leaves, and what it lent goes back when it has gone.
    private func withdrawNow(_ owner: Presented) {
        guard presented === owner else { return }
        let sheet = owner.alert.window
        presenter?.dialogs.clear(above: sheet)
        guard presented === owner else { return }
        let wasKey = sheet.isKeyWindow
        if let window = owner.window, window.attachedSheet === sheet {
            SheetTransitions.animate { window.endSheet(sheet, returnCode: .abort) }
        }
        sheet.orderOut(nil)
        unpresent(owner, wasKey: wasKey)
        endPrompt(owner)
    }

    /// Takes a popover's alert off its sheet, its popover staying open, painted (`MenuHost.paintAlert`). It is no
    /// longer presented, and `handOff` paints it before a prompt's field goes back to the page and commits, so the
    /// field's `change` handlers find it open. Its sheet ends in its `SheetTransitions` turn with no `toggle`.
    func unsheet(_ owner: Presented, handOff: () -> Void) {
        assert(presented === owner && owner.popover, "only the presented popover's alert leaves its sheet")
        let keyPopover = owner.keyPopover
        let wasKey = owner.alert.window.isKeyWindow
        let order = owner.order
        unsheeting.append(order)
        owner.withdrawn = true
        owner.keyPopover = nil
        unpresent(owner, wasKey: false, closed: false)
        handOff()
        endPrompt(owner)
        let sheet = owner.alert.window
        SheetTransitions.perform { [weak self, weak window = owner.window, weak keyPopover] in
            self?.presenter?.dialogs.clear(above: sheet)
            let sheetWasKey = wasKey || sheet.isKeyWindow
            if let window, window.attachedSheet === sheet { SheetTransitions.animate { window.endSheet(sheet, returnCode: .abort) } }
            sheet.orderOut(nil)
            guard let self else { return }
            if let index = self.unsheeting.firstIndex(of: order) { self.unsheeting.remove(at: index) }
            self.restoreKeyPopover(keyPopover, parent: window, wasKey: sheetWasKey)
        }
    }

    private func restoreKeyPopover(_ popover: NSWindow?, parent: NSWindow?, wasKey: Bool) {
        guard let menus = presenter?.menus else { return }
        // AppKit makes the sheet's parent key as the sheet ends, and a transient popover closes when another
        // window becomes key: the popover's window is key again before it is transient again.
        if presented == nil, let popover, popover.isVisible,
           menus.focusWindows.contains(where: { $0 === popover }),
           wasKey || parent?.isKeyWindow == true || NSApp.isActive && NSApp.keyWindow == nil {
            popover.makeKey()
        }
        menus.modalChanged()
    }

    private func unpresent(_ owner: Presented, wasKey: Bool, closed: Bool = true) {
        guard presented === owner else { return }
        presented = nil
        if closed, let pop = owner.node { presenter?.popoverEvents.changed(pop, open: false) }
        restoreKeyPopover(owner.keyPopover, parent: owner.window, wasKey: wasKey)
        presenter?.shortcuts.sync()
    }
    /// `close(id)` from an action, or the dialog's own `command="close"`
    /// from elsewhere: the alert ends as its cancel ends it. True when
    /// `node` was the alert.
    @discardableResult
    func close(_ node: NodeView, notify: Bool = true) -> Bool {
        guard let owner = presented, owner.node === node else { return false }
        // Withdrawn already, its sheet still to leave: it has closed once.
        if owner.withdrawn { return true }
        withdraw(owner)
        if notify { node.queueDialogClose() }
        return true
    }
    /// After a batch: an alert that no longer shows what is there ends, and
    /// nothing it showed is pressed.
    func sync() {
        guard let owner = presented, !owner.withdrawn else { return }
        if !owner.fields.isEmpty { followPrompt(owner) }
        if valid(owner) {
            for row in owner.rows { row.node?.rejectNativeActiveProperties(on: "NSAlert button") }
            syncEscape(owner)
        } else {
            if owner.popover, owner.stack != nil, let pop = owner.node {
                presenter?.menus.closeDependents(of: pop, restoreFocus: false)
            }
            guard presented === owner, !owner.withdrawn else { return }
            owner.withdrawn = true
            SheetTransitions.run { [weak self, weak owner] in
                if let owner { self?.withdrawNow(owner) }
            }
        }
    }

    private static let fieldWidth: CGFloat = 228
    /// A prompt (`kernel/src/confirmation.rs`): the alert's accessory view
    /// holds the authored input's field, lent as the toolbar's search field
    /// is (`NodeView.lendFieldToAlert`): the node is its delegate and it edits
    /// in the session's editor, so its value writes, `beforeinput` and
    /// `maxlength`, composition, selection, focus and every event are the
    /// input's, as in the page. It takes the keyboard first.
    private func prompt(_ owner: Presented, _ fields: [NodeView]) {
        guard !fields.isEmpty else { return }
        let stack = NSStackView()
        stack.orientation = .vertical
        stack.spacing = 8
        for node in fields {
            guard let field = node.lendFieldToAlert() else { continue }
            field.translatesAutoresizingMaskIntoConstraints = false
            owner.widths.append(field.widthAnchor.constraint(equalToConstant: Self.fieldWidth))
            stack.addArrangedSubview(field)
            owner.fields.append(node)
        }
        NSLayoutConstraint.activate(owner.widths)
        stack.setFrameSize(stack.fittingSize)
        owner.alert.accessoryView = stack
        owner.alert.window.initialFirstResponder = owner.fields.first?.field
    }
    /// A prompt's input whose `type` changed to or from `password` while
    /// its field is lent: a field of the new class takes the old one's place
    /// in the accessory view, its width and its first responder, keeping
    /// the editing and its selection (`NodeView.replaceField`).
    func relend(_ node: NodeView) {
        guard let owner = presented, let index = owner.fields.firstIndex(where: { $0 === node }), owner.widths.indices.contains(index),
              let old = node.field, let stack = old.superview as? NSStackView, let at = stack.arrangedSubviews.firstIndex(of: old) else { return }
        let lent = node.makeAlertField(like: old)
        lent.translatesAutoresizingMaskIntoConstraints = false
        owner.widths[index].isActive = false
        owner.widths[index] = lent.widthAnchor.constraint(equalToConstant: Self.fieldWidth)
        owner.widths[index].isActive = true
        // Read first: AppKit gives the role to an alert button once the field leaves the window.
        let first = owner.alert.window.initialFirstResponder === old
        node.replaceField(old, with: lent) {
            old.removeFromSuperview()
            stack.insertArrangedSubview(lent, at: at)
        }
        if first { owner.alert.window.initialFirstResponder = lent }
        node.syncFieldSide()
        node.syncBarField()
        stack.setFrameSize(stack.fittingSize)
    }
    /// Return in a prompt, one rule on every host (docs/contract-for-agents.md):
    /// the input's `key` handlers first (prevented, nothing more); its
    /// `change`; then its `submit` if it has one, and that is all; else the
    /// default button, as it is once the `change` has run. Whether that
    /// button may then be pressed.
    private func returnThroughField(_ owner: Presented, _ node: NodeView, keyHeard: Bool = false) -> Bool {
        guard let presenter, presenter.views[node.id] === node else { return false }
        if !keyHeard && presenter.keyDown(at: node, "Enter") { return false }
        presenter.commitEdit(node.id, node.fieldText, change: node.handlers.contains("change"))
        if node.handlers.contains("submit") { presenter.submit(node.id); return false }
        // What the `change` did may have ended the alert or changed its button.
        return presented === owner && valid(owner)
    }
    private func pressDefault(_ owner: Presented) {
        guard let index = owner.defaultRow, owner.alert.buttons.indices.contains(index), owner.alert.buttons[index].isEnabled,
              let action = owner.press.action else { return }
        NSApp.sendAction(action, to: owner.press.target, from: owner.alert.buttons[index])
    }
    /// The default button of a prompt, enabled: AppKit gives it Return before
    /// the field, so Return goes through the field here. A click presses it alone.
    @objc private func promptDefault(_ sender: NSButton) {
        guard let owner = presented else { return }
        let event = NSApp.currentEvent
        if event?.type == .keyDown && event?.charactersIgnoringModifiers == "\r", let node = owner.fields.first {
            if returnThroughField(owner, node) { pressDefault(owner) }
            return
        }
        pressDefault(owner)
    }
    /// The cancel's row, when it is not the default (a one-button alert's, on Return).
    private static func cancelRow(_ owner: Presented) -> Int? {
        owner.rows.indices.first { owner.rows[$0].cancel && $0 != owner.defaultRow }
    }
    /// The authored Cancel button Escape answers for `owner`, if any (nil for a one-button alert).
    func cancelButton(of owner: Presented) -> NodeView? {
        Self.cancelRow(owner).flatMap { owner.rows[$0].node }
    }
    /// Whether Escape presses `owner`'s cancel button right now.
    func canEscape(_ owner: Presented) -> Bool {
        guard presented === owner, !owner.withdrawn, escapes(owner), valid(owner),
              let index = Self.cancelRow(owner), owner.alert.buttons.indices.contains(index) else { return false }
        return owner.alert.buttons[index].isEnabled
    }
    /// Whether Escape presses the cancel: not under `closedby="none"`, nor for a popover the platform may
    /// not dismiss (`PopoverKind.platformMayDismiss`), which a computed `popover` can become while it shows.
    private func escapes(_ owner: Presented) -> Bool {
        guard let pop = owner.node else { return false }
        return pop.props["closedby"] != "none" && (!owner.popover || pop.platformMayDismiss)
    }
    /// The cancel's key equivalent, as `escapes` says now.
    private func syncEscape(_ owner: Presented) {
        guard let index = Self.cancelRow(owner), owner.alert.buttons.indices.contains(index) else { return }
        let key = escapes(owner) ? "\u{1b}" : ""
        if owner.alert.buttons[index].keyEquivalent != key { owner.alert.buttons[index].keyEquivalent = key }
    }
    /// The cancel, which Escape and Command-period also press: those are a
    /// close request; a click (or Space with keyboard navigation) is not.
    /// The current event is the last one dequeued, which a click the driver
    /// makes does not replace: only a key at this alert's own window counts.
    @objc private func cancelPressed(_ sender: NSButton) {
        guard let owner = presented, let action = owner.cancelPress.action else { return }
        if !owner.cancelDispatched, let event = NSApp.currentEvent, event.type == .keyDown, event.window === sender.window, DialogHost.isCloseRequest(event) {
            if !owner.popover, let pop = owner.node {
                if presenter?.cancelDialog(pop) == true { return }
                guard presented === owner, !owner.withdrawn, valid(owner) else { return }
                owner.cancelDispatched = true
            }
            owner.closeRequest = true
        }
        NSApp.sendAction(action, to: owner.cancelPress.target, from: sender)
    }
    /// Return from the prompt's field or the key monitor: commit, then press
    /// the default if enabled. The monitor has already dispatched the key.
    /// False when `node` is no field of an alert that is up.
    func fieldReturned(_ node: NodeView, keyHeard: Bool = false) -> Bool {
        guard let owner = presented, owner.fields.contains(where: { $0 === node }) else { return false }
        if returnThroughField(owner, node, keyHeard: keyHeard) { pressDefault(owner) }
        return true
    }
    /// `focus(id)` of a prompt's input: its field in the alert takes the keyboard.
    func focus(_ node: NodeView) -> Bool {
        guard let owner = presented, owner.fields.contains(where: { $0 === node }), let field = node.field, let window = field.window else { return false }
        return window.makeFirstResponder(field)
    }
    /// The driver's typing into an authored field the prompt shows: the
    /// field its node lent the alert takes the text, and the input hears it
    /// as a keystroke. nil when `node` is no field of an alert that is up.
    func type(_ node: NodeView, _ text: String) -> String? {
        guard let owner = presented, owner.fields.contains(where: { $0 === node }), let field = node.field, field.isEnabled, field.isEditable else { return nil }
        field.stringValue = TextInputLimit.prefix(text, props: node.props)
        NotificationCenter.default.post(name: NSControl.textDidChangeNotification, object: field)
        return field.stringValue
    }
    private func endPrompt(_ owner: Presented) {
        NSLayoutConstraint.deactivate(owner.widths)
        owner.widths = []
        guard let presenter else { return }
        for node in owner.fields where presenter.views[node.id] === node {
            presenter.commitEdit(node.id, node.fieldText, change: node.handlers.contains("change"))
            node.reclaimLentField()
        }
        // `owner.fields` stays: the chosen button is pressed on the next turn
        // only while the alert still showed what is there (`valid`).
    }
    /// A prompt follows the page as its field is typed in: its buttons, one
    /// its author disables while the name is empty dimmed, rather than a
    /// change that withdraws the alert. (Its field is the input's own, which
    /// takes the input's props as in the page.)
    private func followPrompt(_ owner: Presented) {
        guard !owner.withdrawn, let pop = owner.node else { return }
        for (index, row) in owner.rows.enumerated() where !row.cancel && owner.alert.buttons.indices.contains(index) {
            guard let node = row.node, presenter?.menus.live(node) == true else { continue }
            row.enabled = choosable(node, in: pop)
            owner.alert.buttons[index].isEnabled = row.enabled
        }
    }
    func reset() {
        if let owner = presented {
            owner.keyPopover = nil
            if owner.withdrawn {
                SheetTransitions.perform { [weak self, weak owner] in
                    if let owner { self?.withdrawNow(owner) }
                }
            } else {
                withdraw(owner)
            }
        }
        answering = nil
    }

    /// The alert's button for an authored one, while it is up.
    private func button(for node: NodeView) -> NSButton? {
        guard let owner = presented, let index = owner.rows.firstIndex(where: { $0.node === node }),
              owner.alert.buttons.indices.contains(index) else { return nil }
        return owner.alert.buttons[index]
    }
    /// The driver's press of an authored button the alert shows (host
    /// activation: AppKit's own click of the alert's button). nil when
    /// `node` is no button of an alert that is up.
    func click(_ node: NodeView) -> Bool? {
        guard let owner = presented, let button = button(for: node) else { return nil }
        guard valid(owner), button.isEnabled else { return false }
        button.performClick(nil)
        return true
    }
    /// A key at the sheet: the button AppKit binds to it (Return the
    /// default, Escape the cancel) is clicked. The sheet of a window that is
    /// not key, a script's, takes no Return from an event, so the driver's
    /// keys come here. False when the key is no button's.
    func key(_ name: String) -> Bool {
        guard let owner = presented, valid(owner) else { return false }
        // A prompt's Return goes through its field, as a person's does.
        if name == "Enter", let node = owner.fields.first { return fieldReturned(node) }
        let index = name == "Enter" ? owner.defaultRow : name == "Escape" && escapes(owner) ? Self.cancelRow(owner) : nil
        guard let index, owner.alert.buttons.indices.contains(index), owner.alert.buttons[index].isEnabled else { return false }
        if name == "Escape" {
            if !owner.popover, let pop = owner.node {
                if presenter?.cancelDialog(pop) == true { return true }
                guard presented === owner, !owner.withdrawn, valid(owner) else { return true }
                owner.cancelDispatched = true
            }
            owner.closeRequest = true
        }
        owner.alert.buttons[index].performClick(nil)
        return true
    }

    /// `state.dialog` (the agent).
    var observation: [String: Any]? {
        presented.flatMap { owner in
            guard let node = owner.node else { return nil }
            return ["kind": "alert", "presentation": "NSAlert", "dialog": Int(node.id), "phase": "open",
                    "title": owner.alert.messageText, "message": owner.alert.informativeText,
                    "buttons": owner.rows.map(\.title),
                    "default": owner.defaultRow.map { owner.rows[$0].title as Any } ?? NSNull(),
                    "sheet": owner.window?.attachedSheet === owner.alert.window]
        }
    }
}
#endif
