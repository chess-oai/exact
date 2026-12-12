// A Markdown editor's inline atoms in the text view (LLP 1045.000 §4, §10
// Q9): each pill is its attachment's picture, which takes no events, so the
// text view finds the atom under a press itself (D7), shows the arrow and
// the `title` tooltip over it on the Mac (D2), and gives assistive
// technology an element for it (D8), after the field: on the Mac its host
// lists it (`NodeView.atomHost`), as VoiceOver's next-item command passes
// over a text view's own children; on iOS it follows the text view in its
// node, as UIKit visits no element's own elements.
import CoreText
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif

extension TextArea {
    #if os(macOS)
    private var atomStorage: NSAttributedString? { textStorage }
    private var atomOrigin: CGPoint { textContainerOrigin }
    #else
    private var atomStorage: NSAttributedString? { textStorage }
    private var atomOrigin: CGPoint { CGPoint(x: textContainerInset.left, y: textContainerInset.top) }
    #endif
    /// Whether the person can edit the text, so a task's box toggles. tvOS has no editable text view (`isEditable` is
    /// unavailable there).
    var takesEdits: Bool {
        #if os(tvOS)
        false
        #else
        isEditable
        #endif
    }

    private func segmentFrame(_ range: NSRange, manager: NSTextLayoutManager, content: NSTextContentManager, origin: CGPoint) -> CGRect? {
        guard let from = content.location(content.documentRange.location, offsetBy: range.location),
              let to = content.location(from, offsetBy: range.length),
              let text = NSTextRange(location: from, end: to) else { return nil }
        manager.ensureLayout(for: text)
        var frame = CGRect.null
        manager.enumerateTextSegments(in: text, type: .standard, options: [.rangeNotRequired]) { _, rect, _, _ in
            if rect.width > 0 { frame = frame.union(rect) }
            return true
        }
        return frame.isNull ? nil : frame.offsetBy(dx: origin.x, dy: origin.y)
    }

    /// Each atom, with its pill's frame in this view's coordinates.
    package func atomFrames() -> [(range: NSRange, atom: MarkupAtom, frame: CGRect)] {
        guard markup != nil, let storage = atomStorage, let manager = textLayoutManager, let content = manager.textContentManager else { return [] }
        let runs = storage.atomRuns
        guard !runs.isEmpty else { return [] }
        let origin = atomOrigin
        return runs.compactMap { range, atom in
            segmentFrame(range, manager: manager, content: content, origin: origin).map { (range, atom, $0) }
        }
    }

    /// Each task checkbox prefix, with its attachment's frame in this view's coordinates.
    package func taskFrames() -> [(range: NSRange, task: MarkupTask, frame: CGRect)] {
        guard markup != nil, let storage = atomStorage, let manager = textLayoutManager, let content = manager.textContentManager else { return [] }
        let runs = storage.taskRuns
        guard !runs.isEmpty else { return [] }
        let origin = atomOrigin
        return runs.compactMap { range, task in
            segmentFrame(range, manager: manager, content: content, origin: origin).map { (range, task, $0) }
        }
    }

    /// The atom whose pill holds `point`, in this view's coordinates.
    package func atom(at point: CGPoint) -> (range: NSRange, atom: MarkupAtom, frame: CGRect)? {
        atomFrames().first { $0.frame.contains(point) }
    }

    /// The task checkbox under `point`, in this view's coordinates. On touch
    /// platforms the hit box expands vertically to 40 pt (picking the nearest
    /// line on overlap) and slightly on the leading edge, never past the checkbox
    /// into the task text.
    package func task(at point: CGPoint) -> (range: NSRange, task: MarkupTask, frame: CGRect)? {
        let frames = taskFrames()
        guard !frames.isEmpty else { return nil }
        #if os(macOS)
        return frames.first { $0.frame.insetBy(dx: -3, dy: -3).contains(point) }
        #else
        var best: ((range: NSRange, task: MarkupTask, frame: CGRect), CGFloat)?
        for item in frames {
            let f = item.frame
            let dy = min(0, (f.height - 40) / 2)
            let hit = CGRect(x: f.minX - 10, y: f.minY + dy, width: f.width + 12, height: max(f.height, 40))
            guard hit.contains(point) else { continue }
            let d = abs(point.y - f.midY)
            if best == nil || d < best!.1 { best = (item, d) }
        }
        return best?.0
        #endif
    }

    /// Toggle the task checkbox at `range` via the Markdown editor's undoable
    /// `toggleTask` path, emitting standard `input` without stealing focus (#2418).
    @discardableResult
    package func toggleTask(_ range: NSRange) -> Bool {
        guard let owner, !owner.disabled, !owner.inert, takesEdits else { return false }
        return owner.toggleMarkupTask(at: range)
    }

    /// Interactive attachment accessibility elements (atoms and task checkboxes)
    /// in document source order.
    var interactiveElements: [Any] {
        if taskElements.isEmpty { return atomElements }
        if atomElements.isEmpty { return taskElements }
        return (atomElements.map { ($0.range.location, $0 as Any) } + taskElements.map { ($0.range.location, $0 as Any) })
            .sorted { $0.0 < $1.0 }.map(\.1)
    }

    /// The pointer is at `point` (nil: it left): a pill it moves onto or off
    /// draws its kind's `:hover` paint or stops (D4), by a restyle.
    package func hoverAtom(at point: CGPoint?) {
        let start = point.flatMap { atom(at: $0) }?.range.location
        guard start != hoveredAtom else { return }
        hoveredAtom = start
        owner?.restyleMarkup()
    }
    /// Whether a kind the field draws has `:hover` paint, which the pointer is followed for.
    private var atomsHover: Bool { markup?.atoms.styles.contains(":hover\"") == true }

    /// A press on an atom: it is selected, then the field's `atompress`
    /// carries it (D5, D7). The modifiers held: Shift, Control, Option, Command.
    @discardableResult
    package func pressAtom(_ range: NSRange, held: (shift: Bool, ctrl: Bool, alt: Bool, meta: Bool) = (false, false, false, false)) -> Bool {
        func liveAtom() -> (owner: NodeView, storage: NSAttributedString, atom: MarkupAtom)? {
            guard let owner, !owner.disabled, !owner.inert, isSelectable, let storage = atomStorage,
                  range.location >= 0, range.length > 0, NSMaxRange(range) <= storage.length,
                  storage.atomRange(at: range.location) == range,
                  let atom = storage.attribute(.markupAtom, at: range.location, effectiveRange: nil) as? MarkupAtom else { return nil }
            return (owner, storage, atom)
        }
        guard liveAtom() != nil else { return false }
        #if os(macOS)
        if window?.firstResponder !== self { window?.makeFirstResponder(self) }
        guard let current = liveAtom() else { return false }
        let source = (current.storage.string as NSString).substring(with: range)
        setSelectedRange(range)
        #else
        if !isFirstResponder { _ = becomeFirstResponder() }
        guard let current = liveAtom() else { return false }
        let source = (current.storage.string as NSString).substring(with: range)
        selectedRange = range
        #endif
        if current.atom.role != "none" {
            current.owner.pressAtom(kind: current.atom.kind, source: source, href: current.atom.href, range: range, held: held)
        }
        return true
    }

    /// The atoms changed (a restyle, a new width, a new face, markup turned
    /// off): what is read and pointed at follows. An element whose atom
    /// keeps its range and role is kept, so VoiceOver's focus on it stays
    /// while its face's name or title changes, as an upload's percentage
    /// does; it is read anew, and on macOS a title change is posted for it.
    package func atomsChanged() {
        let frames = atomFrames()
        let old = atomElements
        #if os(macOS)
        hasAtoms = !frames.isEmpty
        var renamed: [AtomElement] = []
        var renamedTasks: [TaskElement] = [], toggledTasks: [TaskElement] = []
        #endif
        atomElements = frames.compactMap { range, atom, _ in
            guard atom.role != "none" else { return nil }
            guard let kept = old.first(where: { $0.range == range && $0.atom.role == atom.role }) else {
                return AtomElement(field: self, range: range, atom: atom)
            }
            #if os(macOS)
            if kept.atom.spokenName != atom.spokenName || kept.atom.title != atom.title { renamed.append(kept) }
            #endif
            kept.atom = atom
            return kept
        }
        let tasks = taskFrames()
        let oldTasks = taskElements
        taskElements = tasks.map { range, task, _ in
            guard let kept = oldTasks.first(where: { $0.range == range }) else {
                return TaskElement(field: self, range: range, task: task)
            }
            #if os(macOS)
            if kept.task.spokenName != task.spokenName { renamedTasks.append(kept) }
            if kept.task.checked != task.checked { toggledTasks.append(kept) }
            #endif
            kept.task = task
            return kept
        }
        let changed = old.count != atomElements.count || zip(old, atomElements).contains { $0 !== $1 }
            || oldTasks.count != taskElements.count || zip(oldTasks, taskElements).contains { $0 !== $1 }
        let anyInteractive = !frames.isEmpty || !tasks.isEmpty
        #if os(macOS)
        // The tooltip's text is asked of this view when it shows (below).
        removeAllToolTips()
        for (_, atom, frame) in frames where !atom.title.isEmpty { addToolTip(frame, owner: self, userData: nil) }
        window?.invalidateCursorRects(for: self)
        observeAtomLook(anyInteractive)
        trackAtomHover(!frames.isEmpty && atomsHover)
        if !atomElements.isEmpty || !taskElements.isEmpty { Self.atomFields.add(self) } else { Self.atomFields.remove(self) }
        if changed { NSAccessibility.post(element: owner?.atomParent ?? self, notification: .layoutChanged) }
        for element in renamed { NSAccessibility.post(element: element, notification: .titleChanged) }
        for element in renamedTasks { NSAccessibility.post(element: element, notification: .titleChanged) }
        for element in toggledTasks { NSAccessibility.post(element: element, notification: .valueChanged) }
        #else
        installAtomTap(anyInteractive)
        #if os(iOS)
        trackAtomHover(!frames.isEmpty && atomsHover)
        #endif
        guard changed, let owner else { return }
        let listed = interactiveElements
        owner.accessibilityElements = listed.isEmpty ? nil : [self] + listed
        UIAccessibility.post(notification: .layoutChanged, argument: nil)
        #endif
    }
}

#if os(macOS)
extension TextArea: NSViewToolTipOwner {
    /// A pill's `title` (D2), for the tooltip rectangle under `point`.
    package func view(_ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint, userData: UnsafeMutableRawPointer?) -> String {
        atom(at: point)?.atom.title ?? ""
    }

    /// A selected pill draws in the selection's colour, emphasized only in
    /// the key window, and a token pill in the accent colour: each change
    /// restyles it.
    func observeAtomLook(_ on: Bool) {
        let target = on ? window : nil
        guard target.map(ObjectIdentifier.init) != atomLook.window else { return }
        atomLook.tokens.forEach(NotificationCenter.default.removeObserver)
        atomLook = (target.map(ObjectIdentifier.init), [])
        guard let target else { return }
        let restyle = { [weak self] (_: Notification) in
            if let self, self.markup != nil { self.owner?.restyleMarkup() }
        }
        let center = NotificationCenter.default
        atomLook.tokens = [center.addObserver(forName: NSWindow.didBecomeKeyNotification, object: target, queue: .main, using: restyle),
                           center.addObserver(forName: NSWindow.didResignKeyNotification, object: target, queue: .main, using: restyle),
                           center.addObserver(forName: NSColor.systemColorsDidChangeNotification, object: nil, queue: .main, using: restyle)]
    }

    /// What follows the pointer over the pills: a tracking area in the key
    /// window, as AppKit's own hover is.
    private final class AtomHover: NSObject {
        weak var field: TextArea?
        init(_ field: TextArea) { self.field = field }
        @objc func mouseMoved(_ event: NSEvent) { guard let field else { return }; field.hoverAtom(at: field.convert(event.locationInWindow, from: nil)) }
        @objc func mouseEntered(_ event: NSEvent) { mouseMoved(event) }
        @objc func mouseExited(_ event: NSEvent) { field?.hoverAtom(at: nil) }
    }
    func trackAtomHover(_ on: Bool) {
        if on, atomHover == nil {
            let target = AtomHover(self)
            let area = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: target, userInfo: nil)
            addTrackingArea(area)
            atomHover = (target, area)
        } else if !on, let (_, area) = atomHover {
            removeTrackingArea(area)
            atomHover = nil
            hoverAtom(at: nil)
        }
    }

    /// The atom or task checkbox element at a point in screen coordinates,
    /// where assistive technology points: VoiceOver's cursor following the
    /// mouse, the trackpad commander, Accessibility Inspector.
    func atomElement(atScreen point: NSPoint) -> NSAccessibilityElement? {
        guard atomsAccessibilityExposed, let window else { return nil }
        let local = convert(window.convertPoint(fromScreen: point), from: nil)
        if !atomElements.isEmpty, let hit = atom(at: local) {
            return atomElements.first { $0.range == hit.range }
        }
        if !taskElements.isEmpty, let hit = task(at: local) {
            return taskElements.first { $0.range == hit.range }
        }
        return nil
    }
    /// The arrow over a pill or task checkbox; the I-beam elsewhere.
    func addAtomCursorRects() {
        for (_, _, frame) in atomFrames() { addCursorRect(frame, cursor: .arrow) }
        if isEditable { for (_, _, frame) in taskFrames() { addCursorRect(frame, cursor: .arrow) } }
    }
    /// The view a click on a pill or task checkbox lands on: TextKit 2's text
    /// view takes clicks through its own gesture recognizers, before any
    /// `mouseDown`, so they go to `AtomCatcher` instead.
    func atomHit(_ point: NSPoint) -> NSView? {
        guard markup != nil, let owner, !owner.disabled, !owner.inert else { return nil }
        let local = convert(point, from: superview)
        guard (isSelectable && atom(at: local) != nil) || (isEditable && task(at: local) != nil) else { return nil }
        if let catcher = subviews.first(where: { $0 is AtomCatcher }) { return catcher }
        let catcher = AtomCatcher(field: self)
        addSubview(catcher)
        return catcher
    }
    /// A press on a pill: the atom's, not the text's.
    func pressAtom(with event: NSEvent) -> Bool {
        guard markup != nil, isSelectable, let owner, !owner.disabled, !owner.inert, let hit = atom(at: convert(event.locationInWindow, from: nil)) else { return false }
        let flags = event.modifierFlags
        return pressAtom(hit.range, held: (flags.contains(.shift), flags.contains(.control), flags.contains(.option), flags.contains(.command)))
    }
    /// A click on a task checkbox: toggles the task without focusing or moving selection.
    func pressTask(with event: NSEvent) -> Bool {
        guard markup != nil, isEditable, let owner, !owner.disabled, !owner.inert,
              let hit = task(at: convert(event.locationInWindow, from: nil)) else { return false }
        return toggleTask(hit.range)
    }
}

extension TextArea {
    /// The Markdown fields with atoms, whose nodes' hosts list them.
    nonisolated(unsafe) static let atomFields = NSHashTable<TextArea>.weakObjects()

    var atomsAccessibilityExposed: Bool {
        guard let owner, owner.accessibilityExposed else { return false }
        var ancestor: NSView? = self
        while let view = ancestor {
            if view.isHidden { return false }
            if let node = view as? NodeView,
               node.accessibilityHiddenWritten || node.props["accessibilityElementsHidden"] == "true" { return false }
            ancestor = view.superview
        }
        return true
    }
}

extension NodeView {
    /// The node whose elements list this field's atoms, after the field (LLP
    /// 1045.000 D8, §10 Q10): its nearest ancestor that holds more than the
    /// field, or that is an element. VoiceOver's next-item command passes over
    /// a text view's own children, and reads a scroll area that holds more
    /// than one item only when the person interacts with it; one that holds a
    /// single item it passes through, so the atoms go past every wrapper,
    /// scrolling or not, that holds the field alone. An image or a range is a
    /// leaf, which lists nothing, and is passed too. If every ancestor holds
    /// only the field, the outermost eligible one lists the atoms; when that
    /// one scrolls, it lists them beside its scroll view, not in it
    /// (`atomPlacement`). With no eligible ancestor, the field's own node
    /// lists them.
    var atomHost: NodeView? {
        var outermost: NodeView?
        var view = superview
        while let v = view {
            if let node = v as? NodeView, node.props["accessibilityRole"] != "img", node.rangeRole == nil {
                if node.isAccessibilityElement() || Self.holdsMoreThanOneElement(node) { return node }
                outermost = node
            }
            view = v.superview
        }
        return outermost
    }
    /// Whether the node exposes a second child before atoms are inserted.
    /// Asking a node for AXChildren here would ask for its atom host again.
    private static func holdsMoreThanOneElement(_ node: NodeView) -> Bool {
        var found = 0
        func walk(_ v: NSView) -> Bool {
            for sub in v.subviews where !sub.isHidden {
                let node = sub as? NodeView
                if let node, node.accessibilityHiddenWritten || node.props["accessibilityElementsHidden"] == "true" { continue }
                if sub.isAccessibilityElement() { found += 1 }
                else if sub is NodeView {
                    if walk(sub) { return true }
                } else if sub is NSControl || sub.subviews.isEmpty {
                    // AppKit controls can expose a cell instead of the view.
                    found += NSAccessibility.unignoredChildren(from: [sub]).count
                } else if walk(sub) { return true }
                if found > 1 { return true }
            }
            return false
        }
        return walk(node.scroll?.documentView ?? node)
    }
    /// The node that lists this field's atoms, and whether its scroll view
    /// lists them among the scrolled children. A scrolling host that holds
    /// only the field lists them beside its scroll view, which then holds one
    /// item and is passed through.
    private var atomPlacement: (host: NodeView, scrolled: Bool) {
        let host = atomHost ?? self
        guard host.scroll != nil else { return (host, false) }
        return (host, host === self || Self.holdsMoreThanOneElement(host))
    }
    /// The element that lists this field's atoms: a scrolling host's scroll
    /// view when the atoms go among its children, beside the field, the host,
    /// or the element that lists the host's children.
    var atomParent: Any? {
        let (host, scrolled) = atomPlacement
        if scrolled, let scroll = host.scroll { return scroll }
        return host.isAccessibilityElement() ? host : NSAccessibility.unignoredAncestor(of: host)
    }
    /// The atoms of the fields this node hosts, each run after the element
    /// that holds its field, in text order. The children are taken unignored,
    /// as VoiceOver reads them, so a view that holds the field among siblings
    /// (a scroll view's document) is passed into. `inScroll` is a scrolling
    /// node's scroll view asking, for the atoms its children list
    /// (`atomPlacement`); the node itself lists the others after that view.
    func withAtoms(_ children: [Any]?, inScroll: Bool = false) -> [Any]? {
        guard let children, let window, TextArea.atomFields.count > 0 else { return children }
        let hosted = TextArea.atomFields.allObjects.filter { field in
            guard field.window === window, field.atomsAccessibilityExposed,
                  !field.atomElements.isEmpty || !field.taskElements.isEmpty, let node = field.owner else { return false }
            let placement = node.atomPlacement
            return placement.host === self && placement.scrolled == inScroll
        }
        guard !hosted.isEmpty else { return children }
        var listed = NSAccessibility.unignoredChildren(from: children)
        for field in hosted {
            guard let node = field.owner, let at = listed.lastIndex(where: { child in
                guard let view = child as? NSView else { return false }
                return view === node || node.isDescendant(of: view) || view.isDescendant(of: node)
            }) else { continue }
            listed.insert(contentsOf: field.interactiveElements, at: at + 1)
        }
        return listed
    }
}

/// What a click on a pill lands on: it draws nothing and is hit only where
/// `TextArea.atomHit` says.
final class AtomCatcher: NSView {
    weak var field: TextArea?
    private var holdingPress = false
    init(field: TextArea) { self.field = field; super.init(frame: .zero) }
    required init?(coder: NSCoder) { fatalError("not coded") }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    // A press on a pill or task box is the text area's node's `pointerdown` and `pointerup` too.
    // Freeze the owning editor's reveal before dispatch so a `pointerdown`
    // handler or atom selection cannot shift layout until mouse-up or cancellation.
    override func mouseDown(with event: NSEvent) {
        if let field, field.markup != nil {
            if let presenter = field.owner?.presenter {
                if let prev = presenter.mouseChain.earlyArea, prev !== field {
                    presenter.mouseChain.earlyArea = nil
                    prev.earlyPressEnded()
                }
                _ = presenter.mouseLayoutPan
                presenter.mouseChain.earlyArea = field
            }
            holdingPress = true
            field.earlyPressBegan()
        }
        field?.owner?.pointerPressed(event)
        if field?.pressAtom(with: event) != true { _ = field?.pressTask(with: event) }
    }
    override func mouseUp(with event: NSEvent) {
        field?.owner?.pointerReleased(event)
        endPress()
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { endPress() }
    }
    deinit { endPress() }
    private func endPress() {
        guard holdingPress else { return }
        holdingPress = false
        guard let field else { return }
        if field.owner?.presenter?.mouseChain.earlyArea === field {
            field.owner?.presenter?.mouseChain.earlyArea = nil
        }
        field.earlyPressEnded()
    }
    override func isAccessibilityElement() -> Bool { false }
    // The window's hit test lands here, on the pill (`TextArea.atomHit`): the atom's element, or the field itself for a `role="none"` pill.
    override func accessibilityHitTest(_ point: NSPoint) -> Any? { field?.atomElement(atScreen: point) ?? field ?? super.accessibilityHitTest(point) }
}

/// An atom as assistive technology sees it: a button (or link, as
/// declared) named by its face's `ariaLabel` or else its label, described
/// by its title, at its pill. The field's host lists it after the field
/// (`NodeView.withAtoms`), and its parent is the element that lists it
/// (`NodeView.atomParent`). The agent joins it to the field's node, as iOS's
/// container does.
package final class AtomElement: NSAccessibilityElement, InspectionOwned {
    weak var field: TextArea?
    let range: NSRange
    var atom: MarkupAtom
    package var inspectionViewId: UInt32? { field?.owner?.id }
    init(field: TextArea, range: NSRange, atom: MarkupAtom) {
        (self.field, self.range, self.atom) = (field, range, atom)
        super.init()
    }
    package override func accessibilityParent() -> Any? { field?.owner?.atomParent ?? field }
    package override func accessibilityRole() -> NSAccessibility.Role? { atom.role == "link" ? .link : .button }
    package override func accessibilityLabel() -> String? { atom.spokenName }
    package override func accessibilityHelp() -> String? { atom.title.isEmpty ? nil : atom.title }
    package override func isAccessibilityElement() -> Bool {
        field?.atomsAccessibilityExposed ?? false
    }
    package override func accessibilityFrame() -> NSRect {
        guard let field, let window = field.window, let frame = field.atomFrames().first(where: { $0.range == range })?.frame else { return .zero }
        return window.convertToScreen(field.convert(frame, to: nil))
    }
    package override func accessibilityPerformPress() -> Bool {
        guard let field, field.atomsAccessibilityExposed else { return false }
        return field.pressAtom(range)
    }
}

/// A Markdown task checkbox as AppKit assistive technology sees it: a `.checkBox`
/// named by its task text, with value 1 when checked and 0 when unchecked (#2418).
package final class TaskElement: NSAccessibilityElement, InspectionOwned {
    weak var field: TextArea?
    let range: NSRange
    var task: MarkupTask
    package var inspectionViewId: UInt32? { field?.owner?.id }
    init(field: TextArea, range: NSRange, task: MarkupTask) {
        (self.field, self.range, self.task) = (field, range, task)
        super.init()
    }
    package override func accessibilityParent() -> Any? { field?.owner?.atomParent ?? field }
    package override func accessibilityRole() -> NSAccessibility.Role? { .checkBox }
    package override func accessibilityLabel() -> String? { task.spokenName }
    package override func accessibilityValue() -> Any? { NSNumber(value: task.checked ? 1 : 0) }
    package override func isAccessibilityEnabled() -> Bool { field.map { $0.isEditable && $0.owner?.disabled != true } ?? false }
    package override func isAccessibilityElement() -> Bool { field?.atomsAccessibilityExposed ?? false }
    package override func accessibilityFrame() -> NSRect {
        guard let field, let window = field.window, let frame = field.taskFrames().first(where: { $0.range == range })?.frame else { return .zero }
        return window.convertToScreen(field.convert(frame, to: nil))
    }
    package override func accessibilityPerformPress() -> Bool {
        guard let field, field.atomsAccessibilityExposed else { return false }
        return field.toggleTask(range)
    }
}
#else
extension TextArea {
    var atomsAccessibilityExposed: Bool {
        guard let owner, !owner.inert else { return false }
        var ancestor: UIView? = self
        while let view = ancestor {
            if view.isHidden || view.accessibilityElementsHidden { return false }
            ancestor = view.superview
        }
        return true
    }

    private final class AtomTap: NSObject, UIGestureRecognizerDelegate {
        weak var field: TextArea?
        init(_ field: TextArea) { self.field = field }
        func gestureRecognizerShouldBegin(_ g: UIGestureRecognizer) -> Bool {
            guard let field, let owner = field.owner, !owner.disabled, !owner.inert else { return false }
            let pt = g.location(in: field)
            return (field.isSelectable && field.atom(at: pt) != nil) || (field.takesEdits && field.task(at: pt) != nil)
        }
        func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { false }
        @objc func tapped(_ g: UITapGestureRecognizer) {
            guard let field, let owner = field.owner, !owner.disabled, !owner.inert, g.state == .ended else { return }
            let pt = g.location(in: field)
            if field.isSelectable, let hit = field.atom(at: pt) {
                guard field.pressAtom(hit.range) else { return }
                // UIKit's own tap may place a caret after this: the atom stays
                // selected, if it is still there.
                DispatchQueue.main.async { [weak field] in
                    guard let field, field.isSelectable, let owner = field.owner, !owner.disabled, !owner.inert,
                          field.selectedRange.length == 0, field.textStorage.atomRange(at: hit.range.location) == hit.range else { return }
                    field.selectedRange = hit.range
                }
                return
            }
            if field.takesEdits, let hit = field.task(at: pt) {
                _ = ExactSession.personAct(at: field) { field.toggleTask(hit.range) }
            }
        }
    }
    #if os(iOS)
    /// What follows a pointer (a trackpad's, a mouse's) over the pills.
    private final class AtomHover: NSObject {
        weak var field: TextArea?
        init(_ field: TextArea) { self.field = field }
        @objc func hovered(_ g: UIHoverGestureRecognizer) {
            guard let field else { return }
            field.hoverAtom(at: g.state == .began || g.state == .changed ? g.location(in: field) : nil)
        }
    }
    func trackAtomHover(_ on: Bool) {
        if on, atomHover == nil {
            let target = AtomHover(self), hover = UIHoverGestureRecognizer(target: target, action: #selector(AtomHover.hovered(_:)))
            addGestureRecognizer(hover)
            atomHover = (target, hover)
        } else if !on, let (_, hover) = atomHover {
            removeGestureRecognizer(hover)
            atomHover = nil
            hoverAtom(at: nil)
        }
    }
    #endif
    func installAtomTap(_ on: Bool) {
        if on, atomTap == nil {
            let target = AtomTap(self), tap = UITapGestureRecognizer(target: target, action: #selector(AtomTap.tapped(_:)))
            tap.delegate = target
            addGestureRecognizer(tap)
            atomTap = (target, tap)
        } else if !on, let (_, tap) = atomTap {
            removeGestureRecognizer(tap)
            atomTap = nil
        }
    }
}

/// An atom as assistive technology sees it, beside the text view in its
/// node: a button (or link, as declared) named by its face's `ariaLabel` or
/// else its label, described by its title, at its pill.
package final class AtomElement: UIAccessibilityElement {
    weak var field: TextArea?
    let range: NSRange
    var atom: MarkupAtom { didSet { accessibilityLabel = atom.spokenName; accessibilityHint = atom.title.isEmpty ? nil : atom.title } }
    init(field: TextArea, range: NSRange, atom: MarkupAtom) {
        (self.field, self.range, self.atom) = (field, range, atom)
        super.init(accessibilityContainer: field.owner ?? field)
        accessibilityLabel = atom.spokenName
        accessibilityHint = atom.title.isEmpty ? nil : atom.title
        accessibilityTraits = atom.role == "link" ? .link : .button
    }
    package override var accessibilityFrame: CGRect {
        get {
            guard let field, let frame = field.atomFrames().first(where: { $0.range == range })?.frame else { return .zero }
            return UIAccessibility.convertToScreenCoordinates(frame, in: field)
        }
        set {}
    }
    package override func accessibilityActivate() -> Bool {
        guard let field, field.atomsAccessibilityExposed else { return false }
        return ExactSession.personAct(at: field) { field.pressAtom(range) }
    }
}

/// A Markdown task checkbox as UIKit assistive technology sees it (LLP 1115.000
/// D13.3, #2418): `.toggleButton` with localized UIKit value `"1"` / `"0"`.
package final class TaskElement: UIAccessibilityElement {
    weak var field: TextArea?
    let range: NSRange
    var task: MarkupTask { didSet { updateAccessibility() } }
    init(field: TextArea, range: NSRange, task: MarkupTask) {
        (self.field, self.range, self.task) = (field, range, task)
        super.init(accessibilityContainer: field.owner ?? field)
        updateAccessibility()
    }
    private func updateAccessibility() {
        accessibilityLabel = task.spokenName
        accessibilityValue = task.checked ? "1" : "0"
        let enabled = field.map { $0.takesEdits && $0.owner?.disabled != true } ?? false
        accessibilityTraits = enabled ? [.button, .toggleButton] : [.button, .toggleButton, .notEnabled]
    }
    package override var accessibilityFrame: CGRect {
        get {
            guard let field, let frame = field.taskFrames().first(where: { $0.range == range })?.frame else { return .zero }
            return UIAccessibility.convertToScreenCoordinates(frame, in: field)
        }
        set {}
    }
    package override func accessibilityActivate() -> Bool {
        guard let field, field.atomsAccessibilityExposed else { return false }
        return ExactSession.personAct(at: field) { field.toggleTask(range) }
    }
}
#endif

extension NodeView {
    /// An atom's press, as the field's or the text's `atompress` (host kind 59).
    package func pressAtom(kind: String, source: String, href: String, range: NSRange, held: (shift: Bool, ctrl: Bool, alt: Bool, meta: Bool)) {
        presenter?.fieldSelections.flush()
        guard handlers.contains("atompress"), !disabled, !inert, presenter?.views[id] === self, let session = presenter?.session else { return }
        let mods = [(held.shift, "Shift+"), (held.ctrl, "Control+"), (held.alt, "Alt+"), (held.meta, "Meta+")].filter(\.0).map(\.1).joined()
        session.atomPress(node: id, payload: "\(range.location),\(NSMaxRange(range)),\(mods)\n\(kind)\n\(href)\n\(source)")
    }

    /// The scheme of the `href` a reader atom's run carries (`MarkupRuns.atomScheme`)
    static let readerAtomScheme = "exact-atom:"

    /// A reader atom's run detail, `[kind, source, href, start, end, …]`,
    /// from the `href` its run carries (`readerAtomScheme`); nil for any
    /// other run.
    static func readerAtom(_ url: String) -> (detail: [Any], range: NSRange)? {
        guard url.hasPrefix(readerAtomScheme), let json = String(url.dropFirst(readerAtomScheme.count)).removingPercentEncoding,
              let detail = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [Any], detail.count >= 5,
              let start = detail[3] as? Int, let end = detail[4] as? Int, end >= start else { return nil }
        return (detail, NSRange(location: start, length: end - start))
    }

    /// A Markdown reader's `rangeFrame` over source offsets (D7): the union
    /// of the pills whose source ranges meet `start..<end`; collapsed at a
    /// pill's edge, that edge, on the side the paragraph's direction puts
    /// it. Nil where no pill is, and on the Mac for a paragraph its region
    /// reader draws (LLP 1072: 64 KB of text, or 16 KB in 256 runs or more,
    /// a Markdown text being a run per piece), which lays out off the main
    /// thread.
    func readerAtomFrame(_ start: Int, _ end: Int) -> CGRect? {
        guard usesAtomMarkup, let text else { return nil }
        let spec = paragraphSpec()
        var at = 0, frame = CGRect.null
        var leading = false, collapsedAtom: NSRange?
        var collapsedLine: Int?
        for run in spec.runs {
            let length = (run.text as NSString).length
            defer { at += length }
            guard let atom = Self.readerAtom(run.href)?.range else { continue }
            let (s, e) = (atom.location, NSMaxRange(atom))
            guard start == end ? start == s || start == e : s < end && start < e else { continue }
            if start == end {
                if let collapsedAtom, collapsedAtom != atom { continue }
                collapsedAtom = atom
                leading = start == s
            }
            var line: Int?
            if start == end, let paragraph = paragraphLayout() {
                let lines = paragraph.lines.indices.filter {
                    let range = CTLineGetStringRange(paragraph.lines[$0])
                    return range.location < at + length && at < range.location + range.length
                }
                guard let edge = leading ? lines.first : lines.last else { continue }
                if let previous = collapsedLine, previous != edge {
                    guard leading ? edge < previous : edge > previous else { continue }
                    frame = .null
                }
                collapsedLine = edge; line = edge
            }
            let rects = shapedRects(at, at + length, empty: false, font: text.font(run) as CTFont, line: line)
            frame = rects.reduce(frame) { $0.union($1) }
        }
        if start == end, !frame.isNull {
            let rtl = paragraphLayout()?.insets.rtl(at: start) ?? (spec.direction == 1)
            let x = leading != rtl ? frame.minX : frame.maxX
            return CGRect(x: x, y: frame.minY, width: 0, height: frame.height)
        }
        return frame.isNull ? nil : frame
    }

    /// Whether `url` marks a passive (`role="none"`) reader atom: it keeps its
    /// run metadata for `rangeFrame`, exposes no link target, and raises no `atompress`.
    static func isPassiveReaderAtom(_ url: String) -> Bool {
        guard let (detail, _) = readerAtom(url) else { return false }
        return detail.count > 5 && (detail[5] as? String) == "none"
    }

    /// A reader atom's press: the `href` its run carries (`readerAtomScheme`).
    func pressReaderAtom(_ url: String) -> Bool {
        guard url.hasPrefix(Self.readerAtomScheme) else { return false }
        guard let (detail, range) = Self.readerAtom(url) else { return true }
        if detail.count > 5, (detail[5] as? String) == "none" { return true }
        #if os(macOS)
        let flags = NSApp.currentEvent?.modifierFlags ?? []
        let held = (flags.contains(.shift), flags.contains(.control), flags.contains(.option), flags.contains(.command))
        #else
        let held = (false, false, false, false)
        #endif
        pressAtom(kind: detail[0] as? String ?? "", source: detail[1] as? String ?? "", href: detail[2] as? String ?? "",
                  range: range, held: held)
        return true
    }

    /// Each interactive inline atom in a read-only `markup="markdown"` paragraph,
    /// deduplicated by source range so an icon + label pair yields one accessible element.
    struct ReaderAtomRun {
        let url: String
        let range: NSRange
        let role: String
        let label: String
        let title: String
    }

    func readerAtomRuns() -> [ReaderAtomRun] {
        guard usesAtomMarkup, props["atoms"] != nil, isParagraph else { return [] }
        var out: [ReaderAtomRun] = []
        var seen: [NSRange] = []
        for run in paragraphSpec().runs {
            guard run.href.hasPrefix(Self.readerAtomScheme),
                  let (detail, range) = Self.readerAtom(run.href),
                  !seen.contains(range) else { continue }
            seen.append(range)
            let role = detail.count > 5 ? (detail[5] as? String ?? "button") : "button"
            guard role != "none" else { continue }
            let title = detail.count > 6 ? (detail[6] as? String ?? "") : ""
            let aria = detail.count > 7 ? (detail[7] as? String ?? "") : ""
            let shown = detail.count > 8 ? (detail[8] as? String ?? "") : ""
            let label = !aria.isEmpty ? aria : (!shown.isEmpty ? shown : (detail[1] as? String ?? ""))
            out.append(ReaderAtomRun(url: run.href, range: range, role: role, label: label, title: title))
        }
        return out
    }

    var hasReaderAtoms: Bool { !readerAtomRuns().isEmpty }

    #if os(macOS)
    func readerAtomElements() -> [NSAccessibilityElement] {
        readerAtomRuns().map { ReaderAtomAccessibility(owner: self, atom: $0) }
    }
    #else
    func readerAtomElements() -> [UIAccessibilityElement] {
        readerAtomRuns().map { ReaderAtomAccessibility(owner: self, atom: $0) }
    }
    #endif
}

#if os(macOS)
private final class ReaderAtomAccessibility: NSAccessibilityElement, InspectionOwned {
    weak var owner: NodeView?
    let atom: NodeView.ReaderAtomRun
    var inspectionViewId: UInt32? { owner?.id }
    init(owner: NodeView, atom: NodeView.ReaderAtomRun) {
        self.owner = owner; self.atom = atom
        super.init()
        setAccessibilityParent(owner)
        setAccessibilityRole(atom.role == "link" ? .link : .button)
        setAccessibilityLabel(atom.label)
        if !atom.title.isEmpty { setAccessibilityHelp(atom.title) }
    }
    override func accessibilityAttributeNames() -> [NSAccessibility.Attribute] {
        super.accessibilityAttributeNames() + [NSAccessibility.Attribute(rawValue: "AXLanguage"), .enabled]
    }
    override func accessibilityAttributeValue(_ attribute: NSAccessibility.Attribute) -> Any? {
        if attribute.rawValue == "AXLanguage" { return owner?.presenter?.documentLanguage }
        if attribute == .enabled, let owner, owner.disabled || owner.inert || owner.ariaUnavailable { return false }
        return super.accessibilityAttributeValue(attribute)
    }
    override func accessibilityFrame() -> NSRect {
        guard let owner, let window = owner.window,
              let rect = owner.readerAtomFrame(atom.range.location, NSMaxRange(atom.range)) else { return .zero }
        return window.convertToScreen(owner.convert(rect, to: nil))
    }
    override func accessibilityPerformPress() -> Bool {
        guard let owner, !owner.disabled, !owner.inert, owner.handlers.contains("atompress") else { return false }
        let url = atom.url
        let incarnation = owner.incarnation // a list may renew it for another item before then
        DispatchQueue.main.async { [weak owner] in if owner?.incarnation == incarnation { _ = owner?.pressReaderAtom(url) } }
        return true
    }
}
#else
private final class ReaderAtomAccessibility: UIAccessibilityElement, InspectionOwned {
    @NodeRef var owner: NodeView?
    let atom: NodeView.ReaderAtomRun
    var inspectionViewId: UInt32? { owner?.id }
    init(owner: NodeView, atom: NodeView.ReaderAtomRun) {
        _owner = NodeRef(wrappedValue: owner); self.atom = atom
        super.init(accessibilityContainer: owner)
        accessibilityLanguage = owner.presenter?.documentLanguage
        accessibilityLabel = atom.label
        accessibilityHint = atom.title.isEmpty ? nil : atom.title
        var traits: UIAccessibilityTraits = atom.role == "link" ? .link : .button
        if owner.disabled || owner.inert || owner.ariaUnavailable { traits.insert(.notEnabled) }
        accessibilityTraits = traits
    }
    override var accessibilityFrame: CGRect {
        get {
            guard let owner, let rect = owner.readerAtomFrame(atom.range.location, NSMaxRange(atom.range)) else { return .zero }
            return UIAccessibility.convertToScreenCoordinates(rect, in: owner)
        }
        set {}
    }
    override func accessibilityActivate() -> Bool {
        guard let owner, !owner.disabled, !owner.inert, owner.handlers.contains("atompress") else { return false }
        return ExactSession.personAct(at: owner) { owner.pressReaderAtom(atom.url) }
    }
    #if os(iOS)
    /// A draggable node's drag around the reader (LLP 1094.000 D9)
    override var accessibilityDragSourceDescriptors: [UIAccessibilityLocationDescriptor]? {
        get { owner.flatMap { $0.presenter?.dragOut?.descriptors(of: $0, isElement: false) } }
        set { }
    }
    // Its node's drop point (DragInLink.swift)
    override var accessibilityDropPointDescriptors: [UIAccessibilityLocationDescriptor]? {
        get { owner.flatMap { $0.presenter?.dragIn?.dropPoints(of: $0) } }
        set { }
    }
    #endif
}
#endif

extension ExactSession {
    /// An atom's press, to a node that hears `atompress` (host kind 59, LLP 1045.000 D7).
    package func atomPress(node: UInt32, payload: String) {
        guard booted, state != .destroyed, presenter.views[node]?.handlers.contains("atompress") == true else { return }
        apply(runtime.fieldEvent(node, 59, payload, now: now()))
    }
}
