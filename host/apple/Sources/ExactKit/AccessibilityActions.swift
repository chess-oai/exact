import ExactCore
// @ref LLP 1114.008 D1
#if os(macOS)
import AppKit
package typealias PlatformAction = NSAccessibilityCustomAction
#else
import UIKit
package typealias PlatformAction = UIAccessibilityCustomAction
#endif

/// Identifies actions Exact installed on a native field or control so its
/// own actions survive a change to the referenced elements.
private final class ReferencedAction: PlatformAction {
    weak var owner: NodeView?
    var generation: UInt64 = 0
    var reference = ""
    var targetID: UInt32 = 0
}

extension NodeView {
    private func actionRefs(_ run: UInt32?) -> [String] {
        let attrs = run.map { presenter?.inlineText($0)?.props ?? [:] } ?? props
        return Self.idRefs(attrs["accessibilityActions"] ?? "")
    }

    private var actionVisible: Bool {
        #if os(macOS)
        return accessibilityVisible && !accessibilityHiddenByProp
        #else
        guard !authoredAriaHidden else { return false }
        if accessibilityVisible && !accessibilityElementsHidden { return true }
        guard accessibilityExposed, !authoredInert else { return false }
        return presenter?.navigation.tipItem(self)?.0.isEnabled == true || projectedReorderResponder(accessibility: true) != nil
        #endif
    }

    private func canOfferActions(from run: UInt32?) -> Bool {
        guard actionVisible else { return false }
        guard let run else { return true }
        guard let presenter, let source = presenter.inlineText(run) else { return false }
        return !source.hidden && !presenter.inlineHiddenFromAccessibility(source)
    }

    private func actionTarget(_ ref: String, from source: UInt32?) -> (node: NodeView, id: UInt32, name: String)? {
        guard let presenter, presenter.views[id] === self, let id = presenter.chrome.accessibilityID(ref),
              id != (source ?? self.id), let target = presenter.textHost(id), target.actionVisible else { return nil }
        if let run = presenter.inlineText(id) {
            guard target.canActivateInline(id), !presenter.inlineAriaUnavailable(id), !run.hidden,
                  !presenter.inlineHiddenFromAccessibility(run) else { return nil }
            let name = target.inlineName(run, text: target.paragraphText as NSString)
            return (target, id, name)
        }
        guard target.handlers.contains("press") || target.defaultLink != nil, !target.disabled, !target.ariaUnavailable else { return nil }
        return (target, id, target.actionName)
    }

    private var focusedActionID: UInt32? {
        #if os(macOS)
        guard let responder = window?.firstResponder else { return nil }
        return (responder as? InlineKeyView)?.id ?? (responder as? SvgKeyView)?.id ?? presenter?.keyTarget(responder)?.id
        #else
        return presenter?.focusedNode?.id
        #endif
    }

    private func referencedActions(from run: UInt32? = nil, offeredBy: NSObject? = nil) -> [ReferencedAction] {
        guard canOfferActions(from: run) else { return [] }
        let ownerID = id
        #if os(macOS)
        let generation: UInt64 = 0
        #else
        let generation = incarnation
        #endif
        var seen = Set<String>()
        return actionRefs(run).compactMap { ref in
            guard seen.insert(ref).inserted, let (_, id, name) = actionTarget(ref, from: run), !name.isEmpty else { return nil }
            let currentTarget = { [weak self] () -> (node: NodeView, id: UInt32, name: String)? in
                guard let self, self.id == ownerID, self.canOfferActions(from: run), self.actionRefs(run).contains(ref),
                      let target = self.actionTarget(ref, from: run), !target.name.isEmpty else { return nil }
                #if !os(macOS)
                guard generation != 0, self.incarnation == generation else { return nil }
                #endif
                return target
            }
            let press = { [weak self, weak offeredBy] (expected: UInt32?) in
                guard let self, let (node, id, _) = currentTarget(), expected == nil || expected == id, let presenter = self.presenter else { return false }
                let focusBefore = self.focusedActionID, incarnation = self.incarnation // the press may renew it (`still`)
                if id == node.id { presenter.press(id) }
                else if !node.activateInline(id) { return false }
                let focusAfter = self.focusedActionID
                var restore = focusBefore != id && focusAfter == id
                #if !os(macOS)
                // Disabling the pressed control may resign it before its handler returns.
                if focusAfter == nil, presenter.focusEvents.blurring == id, node.formDisabled {
                    let responder = FirstResponder.current
                    restore = responder == nil || responder === self.window
                }
                #endif
                if restore, self.id == ownerID, self.still(incarnation) {
                    #if os(macOS)
                    let source = run.flatMap(presenter.inlineKeyView) ?? presenter.keyView(of: self)
                    self.window?.makeFirstResponder(source.acceptsFirstResponder ? source : nil)
                    let sourceElement: NSAccessibilityProtocol = (offeredBy as? NSAccessibilityProtocol) ?? self
                    sourceElement.setAccessibilityFocused(true)
                    #else
                    if generation != 0, self.incarnation == generation {
                        presenter.focusNode(self)
                        if presenter.focusedNode === node { self.window?.endEditing(true) }
                        UIAccessibility.post(notification: .layoutChanged, argument: offeredBy ?? self)
                    }
                    #endif
                }
                return true
            }
            #if os(macOS)
            let action = ReferencedAction(name: name) { [weak self] in
                guard let target = currentTarget(), let incarnation = self?.incarnation else { return false }
                // Updating a control's AX properties inside AppKit's action callback can fail the client's request.
                // A list may renew this row, or the target's, for another item before then.
                let accepted = target.id, owner = target.node, targetIncarnation = owner.incarnation
                DispatchQueue.main.async { [weak owner] in
                    if self?.incarnation == incarnation, owner?.still(targetIncarnation) == true { _ = press(accepted) }
                }
                return true
            }
            #else
            let action = ReferencedAction(name: name) { _ in press(nil) }
            #endif
            action.reference = ref
            action.owner = self
            action.generation = generation
            action.targetID = id
            return action
        }
    }

    func inlineName(_ run: InlineText, text: NSString) -> String {
        referencedLabel(run.props["accessibilityLabelledBy"]) ?? run.props["accessibilityLabel"].flatMap { $0.isEmpty ? nil : $0 } ?? spokenInlineText(in: run.range, source: text)
    }

    func hasReferencedAction(from run: UInt32? = nil) -> Bool {
        canOfferActions(from: run) && actionRefs(run).contains { actionTarget($0, from: run)?.name.isEmpty == false }
    }

    private var actionName: String {
        #if os(macOS)
        return authoredLabel ?? presenter?.controls.controls[id]?.accessibilityLabel() ?? accessibleName
        #else
        return authoredLabel ?? presenter?.controls.controls[id]?.accessibilityLabel ?? accessibilityLabel ?? accessibleName
        #endif
    }

    package func appendingActions(to platform: [PlatformAction]?, from run: UInt32? = nil, offeredBy: NSObject? = nil) -> [PlatformAction]? {
        guard run != nil || props["accessibilityActions"] != nil else { return platform }
        let actions = referencedActions(from: run, offeredBy: offeredBy)
        return actions.isEmpty ? platform : (platform ?? []) + actions
    }

    /// A native field or control answers for itself. Reconcile its list when
    /// a batch changes either end of the relation.
    func syncControlActions(_ control: PlatformView) {
        #if os(macOS)
        func sync(_ element: NSObject & NSAccessibilityProtocol) {
            if let actions = revisedActions(element.accessibilityCustomActions(), on: element) {
                element.setAccessibilityCustomActions(actions.isEmpty ? nil : actions)
            }
        }
        sync(control)
        // AppKit serves an NSButton or text field through its cell.
        if let cell = (control as? NSControl)?.cell { sync(cell) }
        #else
        syncProjectedActions(control)
        #endif
    }

    #if !os(macOS)
    package static func clearReferencedActions(from element: NSObject) {
        if let actions = element.accessibilityCustomActions, actions.contains(where: { $0 is ReferencedAction }) {
            element.accessibilityCustomActions = actions.filter { !($0 is ReferencedAction) }
        }
    }

    package func syncProjectedActions(_ control: NSObject) {
        if let actions = revisedActions(control.accessibilityCustomActions, on: control) {
            control.accessibilityCustomActions = actions.isEmpty ? nil : actions
        }
    }
    #endif

    private func revisedActions(_ assigned: [PlatformAction]?, on element: NSObject) -> [PlatformAction]? {
        let existing = assigned ?? []
        let old = existing.compactMap { $0 as? ReferencedAction }
        let new = referencedActions(offeredBy: element)
        guard !old.elementsEqual(new, by: { $0.owner === $1.owner && $0.generation == $1.generation && $0.targetID == $1.targetID && $0.reference == $1.reference && $0.name == $1.name }) else { return nil }
        return existing.filter { !($0 is ReferencedAction) } + new
    }

    #if !os(macOS)
    func childrenWithActions(_ children: [Any]?) -> [Any]? {
        guard !actionRefs(nil).isEmpty else { actionSummary = nil; return children }
        guard !isAccessibilityElement, field == nil, textArea == nil, presenter?.controls.controls[id] == nil,
              actionSummary != nil || hasReferencedAction() else { return children }
        let summary = actionSummary ?? ParagraphAccessibility(owner: self)
        actionSummary = summary
        summary.accessibilityFrameInContainerSpace = bounds
        summary.accessibilityLabel = accessibleName
        if let children { return [summary] + children }
        let ordered = Self.accessibilityOrder(subviews).compactMap { $0 as? NSObject }
        return [summary] + nativeAccessibilityElements(declared: ordered, visibleOnly: true)
    }
    #endif
}

#if os(macOS)
extension NodeView {
    /// Clears AppKit accessibility attributes left behind by a previous role
    /// when a node's role changes or is removed at runtime.
    private func clearRoleAccessibilityValues(subrole: Bool = true, value: Bool = true, range: Bool = true, button: Bool = true) {
        if subrole, accessibilitySubrole() != nil { setAccessibilitySubrole(nil) }
        if value, accessibilityValue() != nil { setAccessibilityValue(nil) }
        if range {
            if accessibilityMinValue() != nil { setAccessibilityMinValue(nil) }
            if accessibilityMaxValue() != nil { setAccessibilityMaxValue(nil) }
            if accessibilityValueDescription() != nil { setAccessibilityValueDescription(nil) }
        }
        if button {
            if accessibilityURL() != nil { setAccessibilityURL(nil) }
            if isAccessibilitySelected() { setAccessibilitySelected(false) }
        }
    }

    /// What VoiceOver reaches, as the web's accessibility tree and iOS's
    /// traits have it: a pressable is a button — a link, checkbox, radio,
    /// switch or menu item when its role says so — a labelled image (or
    /// `role="img"`, an svg's) an image, and a `group`, `radiogroup`, `menu`
    /// or `menubar` a container of its children
    /// (`containerRoles`). Headings are paragraphs (`updateTextAccessibility`); names
    /// come from `syncAccessibility`.
    func updateRoleAccessibility() {
        let role = props["accessibilityRole"]
        let declaresActions = props["accessibilityActions"].map { !Self.idRefs($0).isEmpty } ?? false
        if !declaresActions { lastAccessibilityWrite.actionGroup = false }
        let hadElement = super.isAccessibilityElement()
        // A role over a paragraph writes over its text's (`updateTextAccessibility`).
        if actsAsButton { lastAccessibilityWrite.text = nil
            setAccessibilityElement(true)
            if let checked = checkedRole { setAccessibilityChecked(checked.role, checked.state) }
            else { setAccessibilityToggle(pressedState, else: buttonRole) }
            // A link's `AXURL` is its `href`, as a run's is (X78).
            let url = role == "link" ? linkDestination.flatMap { URL(string: $0) } : nil
            if accessibilityURL() != url { setAccessibilityURL(url) }
            setAccessibilitySelected(props["accessibilitySelected"] == "true")
            if hadElement { clearRoleAccessibilityValues(subrole: false, value: false, button: false) }
        } else if kind == "image" || role == "img" { lastAccessibilityWrite.text = nil
            let labelled = authoredLabel != nil
            setAccessibilityElement(labelled)
            setAccessibilityRole(labelled ? .image : nil)
            if hadElement { clearRoleAccessibilityValues() }
        } else if let container = role.flatMap({ Self.containerRoles[$0] }) { lastAccessibilityWrite.text = nil
            setAccessibilityElement(true)
            if accessibilityRole() != container { setAccessibilityRole(container) }
            if hadElement { clearRoleAccessibilityValues() }
        } else if let subrole = groupSubrole.map(NSAccessibility.Subrole.init(rawValue:)) { lastAccessibilityWrite.text = nil
            // A live-region, dialog or region role as WebKit serves it (Core-AAM): a
            // group whose subrole is the role, named only by its author, a
            // paragraph's words its children (`textAccessibilityChildren`).
            setAccessibilityElement(!(isParagraph && allWordsAriaHidden))
            if accessibilityRole() != .group { setAccessibilityRole(.group) }
            if accessibilitySubrole() != subrole { setAccessibilitySubrole(subrole) }
            let hadValue = isParagraph && accessibilityValue() != nil
            if hadElement { clearRoleAccessibilityValues(subrole: false) }
            if hadValue { setAccessibilityLabel(props["accessibilityLabel"]) }
        } else if let range = rangeRole { lastAccessibilityWrite.text = nil
            // A range role is one element, its value between its bounds and
            // its `aria-valuetext` the description, as WebKit serves a drawn
            // one (LLP 1116 D8). Only a change is written: each posts.
            // A meter names the authored view for VoiceOver. It has no native gauge to tint.
            let axRole: NSAccessibility.Role = ["slider": .slider, "meter": .levelIndicator, "scrollbar": .scrollBar, "spinbutton": .incrementor][range] ?? .progressIndicator
            setAccessibilityElement(true)
            if accessibilityRole() != axRole { setAccessibilityRole(axRole) }
            let n = rangeNumbers
            let now = n.map { NSNumber(value: $0.now) }, low = n?.min.map { NSNumber(value: $0) }, high = n?.max.map { NSNumber(value: $0) }
            if (accessibilityValue() as? NSNumber) != now { setAccessibilityValue(now) }
            if (accessibilityMinValue() as? NSNumber) != low { setAccessibilityMinValue(low) }
            if (accessibilityMaxValue() as? NSNumber) != high { setAccessibilityMaxValue(high) }
            let text = props["accessibilityValueText"].flatMap { $0.isEmpty ? nil : $0 }
            if accessibilityValueDescription() != text { setAccessibilityValueDescription(text) }
            if hadElement { clearRoleAccessibilityValues(value: false, range: false) }
        } else if let table = tableRole { lastAccessibilityWrite.text = nil
            // A table's or a description list's element (`TableAccessibility`).
            setAccessibilityElement(true)
            if accessibilityRole() != table.role { setAccessibilityRole(table.role) }
            if accessibilitySubrole() != table.subrole { setAccessibilitySubrole(table.subrole) }
            if hadElement { clearRoleAccessibilityValues(subrole: false) }
        } else if !isParagraph, field == nil, textArea == nil, kind == "view",
                  (declaresActions && (hasReferencedAction() || lastAccessibilityWrite.actionGroup)) || authoredRoleDescription != nil {
            setAccessibilityElement(true)
            // The stored role: both of this view's own getters answer button for a grip.
            if super.accessibilityAttributeValue(.role) as? String != NSAccessibility.Role.group.rawValue { setAccessibilityRole(.group) }
            if hadElement { clearRoleAccessibilityValues() }
            if declaresActions { lastAccessibilityWrite.actionGroup = true }
            let name = accessibleName
            if accessibilityLabel() != name { setAccessibilityLabel(name) }
        } else if !isParagraph, hadElement {
            // None of these roles now (one removed at runtime): a plain view
            // again, as a new one is, without the role's subrole or values.
            // A paragraph is reset by `updateTextAccessibility`.
            setAccessibilityElement(false)
            setAccessibilityRole(nil)
            clearRoleAccessibilityValues()
        } else if isParagraph, hadElement, lastAccessibilityWrite.text == nil {
            clearRoleAccessibilityValues(subrole: false, value: false)
        }
    }
}

/// What `Presenter.tellLanding` tells VoiceOver on the turn after a commit.
struct VoiceOverLanding {
    var scheduled = false
    /// A menu whose rows held the focus closed: the focus it left is told.
    var focusReturns = false
    /// The trigger of a popover that closed with the focus where it was, and
    /// that focus owner: VoiceOver goes to the trigger while it still is.
    var invoker: NodeView?
    weak var invokerFocus: NSView?
    /// The focus at the last landing: one changed since was told by AppKit.
    weak var toldFocus: NSView?
}
#endif

/// The views whose props carry `accessibilityDisabled`, in every presenter,
/// noted as their props change: while there are none, no view is
/// unavailable to assistive technology, and `ariaUnavailable` answers
/// without walking a row's ancestors, which a list's fills asked for each
/// view they set props on. A view stays noted after its presenter lets it
/// go (an exiting view, a popped route UIKit still shows, a parked row keep
/// their props) until its props drop the prop, or it is freed, or its
/// presenter resets and it is in no window. Main thread only.
enum AriaCarriers {
    private struct Carrier { weak var view: NodeView?; let presenter: ObjectIdentifier }
    nonisolated(unsafe) private static var carriers: [ObjectIdentifier: Carrier] = [:]
    nonisolated(unsafe) private static var asked = 0
    /// Whether a view may carry it. Freed carriers are let go every so
    /// often, so one that went with its prop does not keep every walk on.
    static var any: Bool {
        guard !carriers.isEmpty else { return false }
        asked &+= 1
        if asked & 255 == 0 { prune() }
        return !carriers.isEmpty
    }
    static var count: Int { carriers.count }
    static func prune() {
        if carriers.values.contains(where: { $0.view == nil }) { carriers = carriers.filter { $0.value.view != nil } }
    }
    static func note(_ view: NodeView, of presenter: Presenter) {
        if view.props["accessibilityDisabled"] != nil { carriers[ObjectIdentifier(view)] = Carrier(view: view, presenter: ObjectIdentifier(presenter)) }
        else if !carriers.isEmpty { carriers.removeValue(forKey: ObjectIdentifier(view)) }
    }
    /// A reset presenter's carriers that are freed or out of every window.
    static func forget(presenter: Presenter) {
        let reset = ObjectIdentifier(presenter)
        carriers = carriers.filter { $0.value.view != nil && ($0.value.presenter != reset || $0.value.view?.window != nil) }
    }
}
