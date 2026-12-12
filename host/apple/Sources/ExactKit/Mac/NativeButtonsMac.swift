// Native buttons on AppKit (LLP 1069.011): a `button appearance="auto"` is a
// `Control` of type `button`, and its control is AppKit's own `NSButton`,
// its look the `buttonStyles` row's macOS column (`borderless`, `push`,
// `push-accent`, `glass`, `glass-accent`). Its title and symbol are the
// node's face, read from the kernel (`exact_button_face`). The button takes
// the click and runs the node's activation (D4); it is the focus owner and
// relays focus and keys to its node (LLP 1104 D6), and a click on it leaves
// the first responder where it is (LLP 1115.000 D7.1). It is the one
// accessibility element. A glass look's button is the glass body the
// glass-group pass isolates (D9).
#if os(macOS)
import AppKit

/// A native button's cell: AppKit ignores the button, so the cell is the
/// accessibility element VoiceOver lands on. Its show menu (AXShowMenu) is
/// its node's, offered where the node offers it (X84): a `contextPopover`.
final class NativeButtonCellMac: NSButtonCell {
    private var owner: NodeView? { (controlView as? NativeButtonMac)?.owner }
    var imagePadding: NSEdgeInsets?
    var borderlessImage: Bool { !isBordered && imagePosition == .imageOnly && image != nil }
    private func menuContent(_ rect: NSRect) -> NSRect? {
        guard (controlView as? NativeButtonMac)?.written?.face.macMenuRow == true,
              let p = owner?.kernelPadding, p.count == 4 else { return nil }
        let top = p[0] ?? 0, right = p[1] ?? 0, bottom = p[2] ?? 0, left = p[3] ?? 0
        return NSRect(x: rect.minX + left, y: rect.minY + (controlView?.isFlipped == false ? bottom : top),
            width: max(0, rect.width - left - right), height: max(0, rect.height - top - bottom))
    }
    override func imageRect(forBounds rect: NSRect) -> NSRect {
        if let content = menuContent(rect) { return super.imageRect(forBounds: content) }
        guard borderlessImage, let p = imagePadding else { return super.imageRect(forBounds: rect) }
        let content = NSRect(x: rect.minX + p.left, y: rect.minY + (controlView?.isFlipped == false ? p.bottom : p.top),
            width: max(0, rect.width - p.left - p.right), height: max(0, rect.height - p.top - p.bottom))
        return super.imageRect(forBounds: content)
    }
    // AppKit's borderless push cell supplies empty focus bounds and, for
    // some symbols, no mask. Let AppKit ring the image's alpha instead.
    override func focusRingMaskBounds(forFrame cellFrame: NSRect, in controlView: NSView) -> NSRect {
        borderlessImage ? imageRect(forBounds: cellFrame) : super.focusRingMaskBounds(forFrame: cellFrame, in: controlView)
    }
    override func drawFocusRingMask(withFrame cellFrame: NSRect, in controlView: NSView) {
        guard borderlessImage, let image else { super.drawFocusRingMask(withFrame: cellFrame, in: controlView); return }
        drawImage(image, withFrame: imageRect(forBounds: cellFrame), in: controlView)
    }
    /// AppKit's highlight while the mouse holds it, and a held press's beside it (HeldState.swift).
    override var isHighlighted: Bool {
        get { super.isHighlighted || owner?.holds("active") == true }
        set {
            super.isHighlighted = newValue
            (controlView as? NativeButtonMac)?.nativeHighlightChanged()
        }
    }
    override func highlight(_ flag: Bool, withFrame cellFrame: NSRect, in controlView: NSView) {
        super.highlight(flag, withFrame: cellFrame, in: controlView)
        (controlView as? NativeButtonMac)?.nativeHighlightChanged()
    }
    /// A borderless button's title stands inside the padding the kernel
    /// applied at each side it names (an author's, or a list row's inset,
    /// LLP 1138), as UIKit's configuration's content insets place it; a
    /// bezel's title stays AppKit's, centred in its bezel.
    override func titleRect(forBounds rect: NSRect) -> NSRect {
        if let content = menuContent(rect) {
            let title = super.titleRect(forBounds: content)
            // An AppKit button's own text inset is not part of a menu item's title rect.
            return image == nil ? NSRect(x: content.minX, y: title.minY, width: content.width, height: title.height) : title
        }
        guard !isBordered, let p = owner?.kernelPadding, p.count == 4 else { return super.titleRect(forBounds: rect) }
        let left = p[3] ?? 0, right = p[1] ?? 0
        guard left > 0 || right > 0 else { return super.titleRect(forBounds: rect) }
        return super.titleRect(forBounds: NSRect(x: rect.minX + left, y: rect.minY, width: max(0, rect.width - left - right), height: rect.height))
    }
    override func accessibilityPerformShowMenu() -> Bool { owner?.accessibilityPerformShowMenu() ?? false }
    override func isAccessibilitySelectorAllowed(_ selector: Selector) -> Bool {
        selector == #selector(accessibilityPerformShowMenu) ? owner?.isAccessibilitySelectorAllowed(selector) == true : super.isAccessibilitySelectorAllowed(selector)
    }
    private var expandedAttribute: Bool? { owner?.props["accessibilityExpanded"].map { $0 == "true" } }
    override func accessibilityAttributeNames() -> [NSAccessibility.Attribute] {
        var names = super.accessibilityAttributeNames()
        if expandedAttribute != nil {
            if !names.contains(.expanded) { names.append(.expanded) }
        } else {
            names.removeAll { $0 == .expanded }
        }
        return names
    }
    override func accessibilityAttributeValue(_ attribute: NSAccessibility.Attribute) -> Any? {
        if attribute == .expanded { return expandedAttribute }
        if attribute.rawValue == "AXEnabled", owner?.ariaUnavailable == true { return false }
        if attribute == .title, let written = (controlView as? NativeButtonMac)?.written,
           written.label != written.face.title {
            return written.label ?? ""
        }
        return super.accessibilityAttributeValue(attribute)
    }
    /// An assistive app's press (VoiceOver's VO-Space, Switch Control)
    /// clicks once AppKit's request has returned, as an inline run's press
    /// runs (`InlineAccessibility.accessibilityPerformPress`): AppKit answers
    /// the request with the first accessibility error recorded while it is
    /// open, and the update the click makes records one.
    override func accessibilityPerformPress() -> Bool {
        guard isEnabled else { return false }
        DispatchQueue.main.async { _ = super.accessibilityPerformPress() }
        return true
    }
}

/// AppKit's button, as a native button's control.
final class NativeButtonMac: NSButton {
    override class var cellClass: AnyClass? { get { NativeButtonCellMac.self } set {} }
    weak var owner: NodeView?
    override var focusRingMaskBounds: NSRect {
        // NSButton bypasses its cell's focus bounds for borderless images.
        guard let cell = cell as? NativeButtonCellMac, cell.borderlessImage else { return uncovered(super.focusRingMaskBounds) }
        return uncovered(cell.focusRingMaskBounds(forFrame: bounds, in: self))
    }
    private var expandedAttribute: Bool? { owner?.props["accessibilityExpanded"].map { $0 == "true" } }
    /// AppKit ignores the button and exposes its cell, so accessibility
    /// notifications target the cell when present.
    var exposedAccessibilityElement: NSObject {
        if let cell { return cell }
        return self
    }
    override func accessibilityAttributeNames() -> [NSAccessibility.Attribute] {
        var names = super.accessibilityAttributeNames()
        if expandedAttribute != nil {
            if !names.contains(.expanded) { names.append(.expanded) }
        } else {
            names.removeAll { $0 == .expanded }
        }
        return names
    }
    override func accessibilityAttributeValue(_ attribute: NSAccessibility.Attribute) -> Any? {
        if attribute == .expanded { return expandedAttribute }
        if attribute.rawValue == "AXEnabled", owner?.ariaUnavailable == true { return false }
        if attribute == .title, let written, written.label != written.face.title {
            return written.label ?? ""
        }
        return super.accessibilityAttributeValue(attribute)
    }
    override var bezelColor: NSColor? {
        get { super.bezelColor }
        set {
            if !applyingActive, activeBezel != nil { activeBezel = Saved(value: newValue); return }
            super.bezelColor = newValue
        }
    }
    override var contentTintColor: NSColor? {
        get { super.contentTintColor }
        set {
            if !applyingActive, activeTint != nil { activeTint = Saved(value: newValue); return }
            super.contentTintColor = newValue
        }
    }
    override var attributedTitle: NSAttributedString {
        get { super.attributedTitle }
        set {
            if !applyingActive, activeTitle != nil {
                activeTitle = newValue
                let title = NSMutableAttributedString(attributedString: newValue)
                if let ink = super.contentTintColor { title.addAttribute(.foregroundColor, value: ink, range: NSRange(location: 0, length: title.length)) }
                super.attributedTitle = title
                return
            }
            super.attributedTitle = newValue
        }
    }
    override var isEnabled: Bool { didSet { if isEnabled != oldValue { nativeHighlightChanged() } } }
    struct Written: Equatable {
        var face: ButtonFace
        var active: NativeButtonState
        var accent: NSColor?
        var destructive: Bool
        var red: Bool
        /// The author's `disabled`, as written: none and `false` both leave the button enabled.
        var disabled: String?
        var label: String?
        var testId: String?
        var selected: Bool
        var expanded: Bool?
        var pressed: String?
        var role: NSAccessibility.Role
        var appearance: String
        var interactive: Bool
        var toolTip: String?
        func draws(as other: Written) -> Bool {
            var face = face, theirs = other.face
            face.label = nil; theirs.label = nil
            face.spokenTitle = nil; theirs.spokenTitle = nil
            face.rows.button["written"] = nil; theirs.rows.button["written"] = nil
            face.rows.title["written"] = nil; theirs.rows.title["written"] = nil
            face.rows.subtitle["written"] = nil; theirs.rows.subtitle["written"] = nil
            face.rows.symbol["written"] = nil; theirs.rows.symbol["written"] = nil
            return face == theirs && accent == other.accent && destructive == other.destructive && red == other.red
                && disabled == other.disabled && appearance == other.appearance
        }
    }
    var written: Written?
    /// Its authored active properties in motion (NativeButtonState.swift).
    var activeMotion = ActiveMotion()
    private struct Saved<Value> { var value: Value }
    private var activeBezel: Saved<NSColor?>?
    private var activeTint: Saved<NSColor?>?
    private var activeTitle: NSAttributedString?
    private var activeImage: (base: NSImage, shown: NSImage)?
    private func resetActiveColors() { activeBezel = nil; activeTint = nil; activeTitle = nil; activeImage = nil }
    private func restoreActiveColors() {
        if let saved = activeImage {
            if image === saved.shown { image = saved.base }
            activeImage = nil
        }
        if let saved = activeBezel { bezelColor = saved.value; activeBezel = nil }
        if let saved = activeTint { contentTintColor = saved.value; activeTint = nil }
        if let saved = activeTitle {
            let title = NSMutableAttributedString(attributedString: attributedTitle)
            title.removeAttribute(.foregroundColor, range: NSRange(location: 0, length: title.length))
            saved.enumerateAttribute(.foregroundColor, in: NSRange(location: 0, length: min(saved.length, title.length))) { value, range, _ in
                if let value { title.addAttribute(.foregroundColor, value: value, range: range) }
            }
            attributedTitle = title
            activeTitle = nil
        }
    }
    private var nativeDown = false
    func nativeHighlightChanged() {
        guard !applyingActive, nativeDown != (isEnabled && cell?.isHighlighted == true) else { return }
        applyActiveState()
    }
    func configureBase(_ configure: () -> (look: String, glass: Bool)) -> (look: String, glass: Bool) {
        applyingActive = true
        resetActiveColors()
        defer { applyingActive = false }
        return configure()
    }
    private var applyingActive = false
    func applyActiveState() {
        guard let written, let owner, !applyingActive else { return }
        applyingActive = true
        defer { applyingActive = false }
        restoreActiveColors()
        let down = isEnabled && cell?.isHighlighted == true
        nativeDown = down
        if down {
            let rows = written.active.properties(over: written.face.rows)
            if let color = ButtonConfigurationMac.color(rows.button["background_color"], appearance: owner.effectiveAppearance, accent: written.accent) {
                activeBezel = Saved(value: bezelColor)
                bezelColor = color
            }
            if let color = ButtonConfigurationMac.color(rows.title["text_color"], appearance: owner.effectiveAppearance, accent: written.accent) {
                activeTint = Saved(value: contentTintColor)
                contentTintColor = color
                activeTitle = attributedTitle
                let title = NSMutableAttributedString(attributedString: attributedTitle)
                title.addAttribute(.foregroundColor, value: color, range: NSRange(location: 0, length: title.length))
                attributedTitle = title
            }
            if written.face.symbol.map(FaceSymbol.isOriginal) != true, let color = ButtonConfigurationMac.color(rows.symbol["tint_color"], appearance: owner.effectiveAppearance, accent: written.accent), let base = image {
                let path = written.face.symbol.map(FaceSymbol.isCustom) == true
                let shown = path ? FaceSymbol.tinted(base, color)
                    : base.withSymbolConfiguration(NSImage.SymbolConfiguration(paletteColors: [color]))
                        ?? (base.isTemplate ? FaceSymbol.tinted(base, color) : nil)
                if let shown {
                    shown.isTemplate = false
                    activeImage = (base, shown)
                    image = shown
                }
            }
        }
        written.active.present(on: owner, down: down, motion: &activeMotion)
    }
    override func highlight(_ flag: Bool) {
        super.highlight(flag)
        nativeHighlightChanged()
    }
    /// Whether it draws glass: the glass bezel, in the macOS 26 design.
    var isGlass = false
    /// The look drawn, its name in the table's macOS column.
    var drawn = "push"
    // @ref LLP 1104 D6; LLP 1115.000 D7.2 — it takes the focus an action or
    // `autofocus` gives it whatever Keyboard Navigation says, and is a Tab
    // stop as that setting has an `NSButton` (`NodeView.tabStop`).
    override var acceptsFirstResponder: Bool {
        guard let owner, !owner.held else { return false }
        return !refusesFirstResponder && isEnabled && !owner.formDisabled && !owner.inert
            && !isHiddenOrHasHiddenAncestor && !owner.cssVisibilityHidden
    }
    override var canBecomeKeyView: Bool { acceptsFirstResponder && owner?.tabStop == true }
    /// A click gives the button no focus, whatever its `tabindex` (LLP
    /// 1115.000 D7.1). AppKit's window focuses a clicked view that accepts
    /// first responder and needs its panel key, before the mouse-down.
    override var needsPanelToBecomeKey: Bool { false }
    override func becomeFirstResponder() -> Bool {
        guard acceptsFirstResponder else { return false }
        let ok = super.becomeFirstResponder()
        if ok { owner?.focusEntered() }
        return ok
    }
    override func resignFirstResponder() -> Bool {
        let ok = super.resignFirstResponder()
        if ok { owner?.focusLeft() }
        return ok
    }
    override func keyDown(with event: NSEvent) {
        guard acceptsFirstResponder, let owner else { return }
        let name = NodeView.keyName(event)
        if name == "Tab", event.modifierFlags.intersection([.command, .control, .option]).isEmpty, let window {
            owner.presenter?.tab(from: self, back: event.modifierFlags.contains(.shift), in: window)
            return
        }
        // Space presses the focused control. Return is the default button's
        // (LLP 1115.000 D7.3): a dialog's took it before it came here
        // (`DialogHost.key`), and a merely focused button does nothing with
        // it. A menu's row, or a button its author opted in, presses on it
        // (`pressesOnReturn`).
        if name == " " || name == "Enter" && owner.pressesOnReturn {
            performClick(nil)
            return
        }
        if name == "Enter" { return }
        // A painted radio group's or tablist's keys (RoleKeys.swift).
        if owner.presenter?.controls.roleKey(owner, name, held: KeyCodes.held(event.modifierFlags)) == true { return }
        super.keyDown(with: event)
    }
    /// Return's press of a dialog's default button: AppKit's own click, its
    /// flash included. No press moves the focus (`activateNative`).
    func pressAsDefault() { performClick(nil) }
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard owner?.held != true, written?.interactive != false else { return nil }
        return super.hitTest(point)
    }
    /// The click that brings its window forward is AppKit's to answer: true
    /// for a button, false for one with `hasDestructiveAction` (measured on
    /// macOS 27.0.1), so a person's first click on a window behind never
    /// presses Delete. The agent's window is never key, so its every click
    /// counts here as at a node (`NodeView.everyClickCounts`): without it a
    /// destructive button took no click from the driver at all.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { NodeView.countsFirstMouse(event) || super.acceptsFirstMouse(for: event) }
    // `pointerdown`/`pointerup` (LLP 1005 §Events): AppKit's tracking loop
    // takes the button's mouse events, so the node hears them here. The up
    // goes before the action the loop sends, DOM's order.
    override func mouseDown(with event: NSEvent) {
        defer { heldContact = false; cancelsHeldContact = false }
        // A Control-click that a `contextPopover` or `contextmenu` from its
        // node up answers is no click (X85).
        if contextClicked(event) { return }
        owner?.pointerPressed(event)
        // A click leaves the first responder where it is (LLP 1115.000
        // D7.1): AppKit's tracking must not take the editor beside it. The
        // button accepts first responder for Tab, `focus()` and `autofocus`.
        refusesFirstResponder = true
        defer { refusesFirstResponder = false }
        clicked = false
        tracked = (event, NSApp.currentEvent)
        transformedRelease = nil
        defer { tracked = nil; transformedRelease = nil }
        if let owner, let window, owner.drawnOffFrame || owner.placedAncestor != nil {
            trackTransformed(with: event, owner: owner, in: window)
        } else {
            super.mouseDown(with: event)
        }
        owner?.holdPresenter?.mouseLayoutPan.trackingEnded(event)
        owner?.pointerReleased(nil)
        // The loop ends a click with the action; the second of two is then
        // a double click, heard from the node up after its press, the web's
        // order (LLP 1057.001 §1 rule 5), as a node's own `mouseUp` sends it.
        if clicked, let owner { owner.dispatchDblclick(owner.dblclickTarget(event)) }
    }
    /// Tracks a mouse click when this button or an ancestor is drawn off its
    /// AppKit frame (layer transform, 3D plane, view geometry, or canvas
    /// placement): AppKit's `NSCell.trackMouse` converts events by view
    /// geometry alone and misses the drawn face.
    private func trackTransformed(with event: NSEvent, owner: NodeView, in window: NSWindow) {
        guard isEnabled, owner.pressInside(NodeView.point(event, in: window)) else { return }
        var inside = true
        highlight(true)
        defer { highlight(false) }
        while let next = window.nextEvent(matching: [.leftMouseDragged, .leftMouseUp],
                                          until: .distantFuture, inMode: .eventTracking, dequeue: true) {
            let nowInside = !cancelsHeldContact && isEnabled && owner.window === window
                && owner.pressInside(NodeView.point(next, in: window))
            if next.type == .leftMouseDragged {
                if nowInside != inside { inside = nowInside; highlight(inside) }
                continue
            }
            highlight(false)
            transformedRelease = next
            if nowInside { _ = sendAction(action, to: target) }
            break
        }
    }
    /// The tracking loop sent the action: the click landed.
    private var clicked = false
    /// The press AppKit is tracking and the event current as it began: the
    /// action the loop sends at its release carries that click (VoiceOver's
    /// press, with no loop, has none, whatever click is still current).
    private var tracked: (down: NSEvent, before: NSEvent?)?
    private var transformedRelease: NSEvent?
    private var pendingClick: NSEvent?
    func takePendingClick() -> NSEvent? { defer { pendingClick = nil }; return pendingClick }
    /// AppKit has no cancelled mouse-up; an agent's cancellation withdraws its action.
    private var heldContact = false
    private var cancelsHeldContact = false
    func beginHeldContact() { heldContact = true }
    func cancelHeldContact() { if heldContact || tracked != nil { cancelsHeldContact = true } }
    override func sendAction(_ action: Selector?, to target: Any?) -> Bool {
        if let tracked { owner?.holdPresenter?.mouseLayoutPan.trackingEnded(tracked.down) }
        // This guards cancellation, independent of re-entry. AppKit has no cancelled mouse-up.
        guard !cancelsHeldContact else { return false }
        let release = transformedRelease ?? tracked.flatMap { trackedRelease(of: $0.down, after: $0.before) }
        // A release AppKit tracked to its laid-out frame, where a move no longer shows the face, is no click, as one off
        // the face is: neither its press nor its double click
        if let click = release ?? tracked?.down, let owner, !owner.pressInside(NodeView.point(click, in: owner.window)) { return false }
        // Only the release's action takes the click, once: one sent earlier in the loop, or inside this one, has none.
        if release != nil { tracked = nil; transformedRelease = nil }
        clicked = true
        owner?.pointerReleased(nil)
        pendingClick = release
        defer { pendingClick = nil }
        return super.sendAction(action, to: target)
    }
}

extension NSControl {
    /// The release of `down` in which AppKit's tracking loop sends the control's action: the current event, a left
    /// mouse-up in its window with `down`'s event number (a mouse-up carries its mouse-down's, `CGEventField.mouseEventNumber`)
    /// other than `before`, the event current as tracking began. An action sent at any other time carries no click.
    package func trackedRelease(of down: NSEvent, after before: NSEvent?) -> NSEvent? {
        guard let current = NSApp.currentEvent, current.type == .leftMouseUp, current !== before,
              current.eventNumber == down.eventNumber, current.windowNumber == window?.windowNumber else { return nil }
        return current
    }
}

extension NodeView {
    /// A `button appearance="auto"` (LLP 1069.011 D3).
    package var isNativeButton: Bool { kind == "control" && props["type"] == "button" }

    /// Where a native control sits: the isolation container's content when
    /// the glass-group pass made one (D9), else the node.
    package var controlMount: NSView {
        if #available(macOS 26.0, *), let isolation = glassIsolation as? NSGlassEffectContainerView, let content = isolation.contentView {
            return content
        }
        return self
    }

    /// Its face's title, as its control shows it.
    var nativeTitle: String? { (presenter?.controls.controls[id] as? NativeButtonMac)?.written?.face.title }

    /// The native glass button this node shows, the glass body the
    /// glass-group pass isolates (D9); nil for anything else.
    var nativeGlassBody: NSView? {
        guard isNativeButton, let b = presenter?.controls.controls[id] as? NativeButtonMac, b.isGlass else { return nil }
        return b
    }

    /// D4: the button's action is what a custom button's click does, once.
    /// The target is this node or, without a handler, the nearest ancestor
    /// with one, if its box holds the point the mouse was released at, or
    /// the button's centre for a key or an assistive press, each where it
    /// shows; a miss there, or a disabled or inert one, presses nothing, as
    /// iOS resolves it. The focus stays where it is, for a click, for Space
    /// on the focused button and for Return's press of a default button
    /// alike (LLP 1115.000 D7.1): the action's own `focus()` is what moves
    /// it. Then `press` and the canvas's pointer return. `mouse`: the
    /// mouse's press AppKit sent the action for, whose point the press
    /// carries (`Presenter.pressPoint`); a key's has none.
    func activateNative(mouse: NSEvent? = nil) {
        guard let presenter, !disabled, !inert else { return }
        // Through the transforms that show a box elsewhere, as a layout transition moving it does, which AppKit's
        // `convert` leaves out
        let point = mouse.map { NodeView.point($0, in: window) } ?? drawnPoint(NSPoint(x: bounds.midX, y: bounds.midY))
        var target: NodeView?, bubbled = false
        var path = PressPath()
        var at: NSView? = self
        while let view = at {
            if let node = view as? NodeView {
                if node.disabled || (bubbled ? node.authoredInert : node.inert) { break }
                path.nodes.append(PressNode(node, bubbled: bubbled))
                // Its own command is a press as its handler is (a close row in a dialog).
                if node.pressable {
                    // Its own press is the action AppKit sent, whose release `sendAction` tested; an ancestor's by where
                    // it shows, a release as a click is tested and a key's centre by the box alone, with no pointer's slop
                    if bubbled || node === self || (mouse == nil ? node.bounds.contains(node.local(point)) : node.pressInside(point)) { target = node }
                    break
                }
            }
            if let node = view as? NodeView, let parent = presenter.presentationParent(of: node) {
                bubbled = true
                path.crossings.append(PressCrossing(node, parent: parent, presenter: presenter))
                at = parent
            } else { at = view.superview }
        }
        guard let target else { return }
        if bubbled {
            presenter.commitPendingEdit()
            guard path.isLive else { return }
        }
        guard presenter.views[target.id] === target else { return }
        presenter.menus.activating(from: self, pressing: target) {
            presenter.press(target.id, bubbled: bubbled, nativeClick: mouse, input: $0)
        }
        if !bubbled { target.finishPointerPress() }
    }
}

extension NodeView {
    /// A field's text: its own `color`, or the colour around it where a
    /// look writes `color="unset"`, else the design's `FieldText`, else the
    /// platform's; an inherited colour does not otherwise tint a field
    /// (LLP 1115 D4, LLP 1121 D9).
    /// A field of the author's own (`appearance="none"`) is their box, and
    /// inherits as text does.
    package var fieldInk: NSColor {
        usesTextColor || !isNativeTextControl ? color("text_color", SystemColor.canvasText) : ThemeRoles.color("FieldText", in: self, or: SystemColor.canvasText)
    }

    /// Whether the author wrote the style row `key` on this node (it is false of a value the node only
    /// inherits and of a row the compiler implied), as iOS reads it.
    package func wrote(_ key: String) -> Bool {
        guard case .array(let rows)? = style["written"] else { return false }
        return rows.contains(.string(key))
    }
}

extension ControlHost {
    func makeNativeButton(_ node: NodeView) -> NSControl {
        let button = NativeButtonMac(title: "", target: nil, action: nil)
        button.owner = node
        button.refusesFirstResponder = false
        return button
    }

    @objc func nativePressed(_ sender: NSControl) {
        guard let button = sender as? NativeButtonMac else { return }
        button.owner?.activateNative(mouse: button.takePendingClick())
    }

    /// Its look, face, accent, enabled state and accessibility, written only
    /// when one of them changes. The enabled state is written only when the
    /// author's `disabled` changes, so a hatch's `isEnabled` holds through a
    /// redraw; a new button has none and is enabled.
    func configureNative(_ button: NativeButtonMac, _ owner: NodeView, accent: NSColor?) {
        let face = self.face(owner.id)
        defer { button.written?.active.present(on: owner, down: button.isEnabled && button.cell?.isHighlighted == true, motion: &button.activeMotion) }
        // A destructive button is the destructive role AppKit draws (`hasDestructiveAction`), in the platform's red as
        // a hand-built pane's is: the accent it only inherits leaves it red, as on iOS, and an accent written on the
        // button itself wins over the red (LLP 1116.008; LLP 1115: what the author writes wins).
        let destructive = owner.props["destructive"] == "true"
        let red = destructive && !owner.wrote("accent_color")
        let accent = red ? NSColor.systemRed : accent
        let written = NativeButtonMac.Written(
            face: face, active: NativeButtonState(owner), accent: accent, destructive: destructive, red: red, disabled: owner.props["disabled"],
            label: owner.authoredLabel ?? face.accessibleTitle, testId: owner.props["testId"],
            selected: owner.props["accessibilitySelected"] == "true" || owner.checkedRole.map { $0.role == "radio" && $0.state == "true" } == true,
            expanded: owner.props["accessibilityExpanded"].map { $0 == "true" },
            pressed: owner.pressedState, role: owner.isMenuItem ? .menuItem : .button, appearance: owner.effectiveAppearance.name.rawValue,
            interactive: owner.style["pointer_events"]?.string != "none",
            // HTML's `title`, else an icon-only button's label: AppKit's help
            // tag, as a toolbar item's label is (LLP 1115 wave 1).
            toolTip: owner.props["title"] ?? (face.title == nil ? owner.authoredLabel : nil))
        guard button.written != written else { return }
        let previous = button.written
        if !face.known, previous?.face.style != face.style {
            presenter.session?.log("buttonStyle `\(face.style ?? "")` is not a button style; drawing bordered")
        }
        let redraw = previous.map { !$0.draws(as: written) } ?? true
        let disables = previous?.disabled != written.disabled
        button.written = written
        if redraw {
            let (look, glass) = button.configureBase {
                if disables { button.isEnabled = !owner.disabled }
                return ButtonConfigurationMac.apply(face, to: button, appearance: owner.effectiveAppearance, accent: accent, destructive: destructive, red: red)
            }
            button.drawn = look
            if button.isGlass != glass {
                button.isGlass = glass
                owner.syncGlassSlot()
            }
        }
        button.applyActiveState()
        button.setAccessibilityLabel(written.label)
        button.setAccessibilityIdentifier(written.testId)
        if button.toolTip != written.toolTip { button.toolTip = written.toolTip }
        button.setAccessibilitySelected(written.selected)
        // A menu's row is AppKit's menu item, as a custom button's is (`NodeView.buttonRole`).
        button.setAccessibilityToggle(written.pressed, else: written.role)
        // A `radio` is AXRadioButton, its value whether it is checked (a radio group's segment kept as authored).
        if let checked = owner.checkedRole, checked.role == "radio" { button.setAccessibilityChecked(checked.role, checked.state) }
        if let previous, previous.expanded != written.expanded {
            NodeView.postAccessibility(button.exposedAccessibilityElement, .valueChanged)
        }
    }

    /// What the agent's `layout` says of a native button (D10).
    func nativeObservation(_ button: NativeButtonMac) -> [String: Any] {
        let face = button.written?.face ?? ButtonFace()
        let rows = ButtonConfigurationMac.observation(face, button: button)
        var standIns = rows.compactMapValues { ($0 as? [String: Any])?["standIn"] as? String }
        let mapped = ButtonConfigurationMac.look(face)
        if mapped.standIn || mapped.name != button.drawn {
            standIns["buttonStyle"] = "AppKit draws \(button.drawn) for \(face.style ?? "")"
        }
        if !button.isEnabled, button.written?.accent != nil, button.bezelColor != nil {
            standIns["accent-color"] = "AppKit applies its disabled bezel tint despite the authored accent"
        }
        return ["view": "NSButton", "style": face.style as Any, "drawn": button.drawn, "title": face.title as Any,
                "symbol": FaceSymbol.observed(face.symbol, icon: face.symbolIcon) as Any, "enabled": button.isEnabled,
                "rows": rows, "standIns": standIns, "imagePosition": button.imagePosition.rawValue,
                "pointerEvents": button.written?.interactive == false ? "none" : "auto",
                "size": [InspectionValue.r2(button.frame.width), InspectionValue.r2(button.frame.height)]]
    }
}
extension Presenter {
    /// Dispatches `onPress` with isolated press state so nested eventless presses stay neutral.
    package func dispatchPress(_ id: UInt32, held: String = "", click: NSEvent? = nil, nativeClick: NSEvent? = nil, at: CGPoint? = nil, input: PressInput? = nil) {
        let saved = (pressHeld, pressClick, self.nativeClick, pressWindowPoint, pressGivenInput)
        pressHeld = held; pressClick = click; self.nativeClick = nativeClick; pressWindowPoint = at; pressGivenInput = input
        defer { (pressHeld, pressClick, self.nativeClick, pressWindowPoint, pressGivenInput) = saved }
        onPress?(id)
    }

    func dispatchButtonAncestor(_ source: NodeView, fromNativeMenu: Bool = false, bubbled: Bool = false, held: String = "", click: NSEvent? = nil, nativeClick: NSEvent? = nil, at: CGPoint? = nil, input: PressInput? = nil) {
        let eventPoint = (click ?? nativeClick).flatMap { [.leftMouseDown, .leftMouseUp].contains($0.type) ? NodeView.point($0, in: source.window) : nil } ?? at
        let centre: CGPoint? = eventPoint != nil || !source.isNativeButton || fromNativeMenu || bubbled
            || source.window == nil || source.bounds.isEmpty || source.isHiddenOrHasHiddenAncestor
            || toolbar.contains(source) || segments.shown(source) != nil
            || sidebar.shows(source) != nil || dataTables.shows(source) != nil
            ? nil
            : source.drawnPoint(NSPoint(x: source.bounds.midX, y: source.bounds.midY))
        guard let listener = buttonPressListener(above: source, at: eventPoint ?? centre, pointer: eventPoint != nil) else { return }
        dispatchPress(listener.id, held: held, click: click, nativeClick: nativeClick, at: at, input: input)
    }
}
#endif
