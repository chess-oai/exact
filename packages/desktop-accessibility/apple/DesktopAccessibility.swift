#if os(macOS)
// Cross-app accessibility hit testing for macOS (LLP 1133.025 D1a).
import AppKit
import ApplicationServices
import ExactPackage

public final class DesktopAccessibility: ExactPackage {
    private let context: ExactPackageContext
    private static let askedKey = "exact.desktop-accessibility.asked"
    private let trustedFn: (Bool) -> Bool
    private let isActiveFn: () -> Bool
    private let askedFn: () -> Bool
    private let setAskedFn: (Bool) -> Void
    private let hitAtFn: (Float, Float, @escaping () -> Bool, @escaping () -> Bool) -> [String: Any]
    private var observer: NSObjectProtocol?
    private let lock = NSLock()
    private var stopped = false
    private var hasStopped: Bool { lock.withLock { stopped } }

    public convenience init(context: ExactPackageContext) {
        self.init(
            context: context,
            trusted: { prompt in Self.systemTrusted(prompt: prompt) },
            isActive: { NSApp.isActive },
            asked: { UserDefaults.standard.bool(forKey: Self.askedKey) },
            setAsked: { UserDefaults.standard.set($0, forKey: Self.askedKey) },
            hitAt: { x, y, trusted, asked in Self.hit(x, y, trusted: trusted, asked: asked) }
        )
    }

    init(
        context: ExactPackageContext,
        trusted: @escaping (Bool) -> Bool,
        isActive: @escaping () -> Bool,
        asked: @escaping () -> Bool,
        setAsked: @escaping (Bool) -> Void,
        hitAt: @escaping (Float, Float, @escaping () -> Bool, @escaping () -> Bool) -> [String: Any]
    ) {
        self.context = context
        self.trustedFn = trusted
        self.isActiveFn = isActive
        self.askedFn = asked
        self.setAskedFn = setAsked
        self.hitAtFn = hitAt
    }

    private static func systemTrusted(prompt: Bool = false) -> Bool {
        let key = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
        return AXIsProcessTrustedWithOptions([key: prompt] as CFDictionary)
    }

    private func status() -> [String: Any] {
        ["available": true, "state": Self.trustState(trusted: trustedFn(false), asked: askedFn())]
    }

    static func trustState(trusted: Bool, asked: Bool) -> String {
        trusted ? "granted" : (asked ? "denied" : "prompt")
    }

    static func deniedError(asked: Bool) -> [String: String] {
        asked ? ["error": "NotAllowedError"] :
            ["error": "NotAllowedError", "message": "requestAccessibility first"]
    }

    public func later(_ name: String, _ args: [String: Any], preferred: Any?,
                      reply: @escaping ([String: Any]) -> Void) {
        switch name {
        case "accessibilityStatus":
            if observer == nil {
                observer = NotificationCenter.default.addObserver(
                    forName: NSApplication.didBecomeActiveNotification,
                    object: nil,
                    queue: .main
                ) { [weak self] _ in
                    self?.context.changed("desktop-accessibility.accessibilityStatus")
                }
            }
            reply(status())
        case "requestAccessibility":
            if !trustedFn(false) {
                guard isActiveFn() else { return reply(["error": "NotAllowedError"]) }
                setAskedFn(true)
                _ = trustedFn(true)
            }
            context.changed("desktop-accessibility.accessibilityStatus")
            reply(status())
        case "elementAtPoint":
            guard let x = Self.coordinate(args["x"]), let y = Self.coordinate(args["y"]) else {
                return reply(["error": "TypeError"])
            }
            let trustedCheck = { self.trustedFn(false) }
            let askedCheck = self.askedFn
            let hitAt = self.hitAtFn
            // The hit can belong to this process. Leave its main thread free to answer AX.
            DispatchQueue.global(qos: .userInitiated).async {
                let answer = self.hasStopped ? ["error": "AbortError"] : hitAt(x, y, trustedCheck, askedCheck)
                DispatchQueue.main.async {
                    if self.hasStopped { return reply(["error": "AbortError"]) }
                    if answer["error"] == nil && !trustedCheck() {
                        return reply(Self.deniedError(asked: askedCheck()))
                    }
                    reply(answer)
                }
            }
        default:
            reply(["error": "NotSupportedError"])
        }
    }

    public func release(_ name: String) {
        if name == "accessibilityStatus", let observer {
            NotificationCenter.default.removeObserver(observer)
            self.observer = nil
        }
    }

    public func destroy(_ done: @escaping () -> Void) {
        lock.withLock { stopped = true }
        release("accessibilityStatus")
        done()
    }

    static func coordinate(_ value: Any?) -> Float? {
        guard let number = value as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID(),
              number.doubleValue.isFinite else { return nil }
        let coord = Float(number.doubleValue)
        return coord.isFinite ? coord : nil
    }

    static func mapRole(role: String, subrole: String) -> String {
        subroles[subrole] ?? roles[role] ?? "generic"
    }

    static func trimmed(_ text: String?) -> String? {
        guard let text else { return nil }
        let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return value.isEmpty ? nil : value
    }

    static func resolvedName(
        subrole: String,
        title: String?,
        description: String?,
        titleElementTitle: String?,
        titleElementDescription: String?,
        titleElementRole: String?,
        titleElementValue: String?
    ) -> String {
        if subrole == kAXSecureTextFieldSubrole { return "" }
        if let text = trimmed(title) ?? trimmed(description) { return text }
        if let text = trimmed(titleElementTitle) ?? trimmed(titleElementDescription) { return text }
        // A static label exposes its displayed text as AXValue. Only this explicit
        // label relation can supply it. The hit control's value is never read.
        guard titleElementRole == kAXStaticTextRole else { return "" }
        return trimmed(titleElementValue) ?? ""
    }

    private enum Failure: String, Error {
        case missing = "NotFoundError", failed = "OperationError", denied = "NotAllowedError"
    }

    private static func check(_ status: AXError) throws {
        switch status {
        case .success: return
        case .apiDisabled: throw Failure.denied
        case .noValue, .attributeUnsupported, .invalidUIElement: throw Failure.missing
        default: throw Failure.failed
        }
    }

    private static func attribute(_ element: AXUIElement, _ key: String) throws -> CFTypeRef? {
        var result: CFTypeRef?
        let status = AXUIElementCopyAttributeValue(element, key as CFString, &result)
        if status == .attributeUnsupported || status == .noValue { return nil }
        try check(status)
        return result
    }

    private static func name(_ element: AXUIElement, subrole: String) throws -> String {
        if subrole == kAXSecureTextFieldSubrole { return "" }
        let ownTitle = try attribute(element, kAXTitleAttribute) as? String
        let ownDescription = try attribute(element, kAXDescriptionAttribute) as? String
        if let text = trimmed(ownTitle) ?? trimmed(ownDescription) { return text }
        guard let namedBy = try attribute(element, kAXTitleUIElementAttribute),
              CFGetTypeID(namedBy) == AXUIElementGetTypeID(), !CFEqual(namedBy, element) else {
            return ""
        }
        let titleElement = namedBy as! AXUIElement
        let labelTitle = try attribute(titleElement, kAXTitleAttribute) as? String
        let labelDescription = try attribute(titleElement, kAXDescriptionAttribute) as? String
        if let text = trimmed(labelTitle) ?? trimmed(labelDescription) { return text }
        let labelRole = try attribute(titleElement, kAXRoleAttribute) as? String
        let labelValue = labelRole == kAXStaticTextRole
            ? (try attribute(titleElement, kAXValueAttribute) as? String)
            : nil
        return resolvedName(
            subrole: subrole,
            title: ownTitle,
            description: ownDescription,
            titleElementTitle: labelTitle,
            titleElementDescription: labelDescription,
            titleElementRole: labelRole,
            titleElementValue: labelValue
        )
    }

    private static func unpack<T>(_ element: AXUIElement, _ key: String,
                                   _ type: AXValueType, _ result: inout T) throws -> Bool {
        guard let value = try attribute(element, key), CFGetTypeID(value) == AXValueGetTypeID() else {
            return false
        }
        return withUnsafeMutablePointer(to: &result) { AXValueGetValue(value as! AXValue, type, $0) }
    }

    private static func hit(
        _ x: Float,
        _ y: Float,
        trusted: () -> Bool,
        asked: () -> Bool
    ) -> [String: Any] {
        guard trusted() else { return deniedError(asked: asked()) }
        do {
            var hit: AXUIElement?
            try check(AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), x, y, &hit))
            guard let hit else { throw Failure.missing }
            var position = CGPoint.zero, size = CGSize.zero, pid: pid_t = 0
            try check(AXUIElementGetPid(hit, &pid))
            guard pid > 0, let role = try attribute(hit, kAXRoleAttribute) as? String,
                  try unpack(hit, kAXPositionAttribute, .cgPoint, &position),
                  try unpack(hit, kAXSizeAttribute, .cgSize, &size),
                  [position.x, position.y, size.width, size.height].allSatisfy(\.isFinite),
                  size.width >= 0, size.height >= 0 else { throw Failure.missing }
            let subrole = try attribute(hit, kAXSubroleAttribute) as? String ?? ""
            let title = try name(hit, subrole: subrole)
            let app = NSRunningApplication(processIdentifier: pid)
            var owner: [String: Any] = ["name": app?.localizedName ?? "", "pid": pid]
            if let id = app?.bundleIdentifier { owner["bundleId"] = id }
            return [
                "role": mapRole(role: role, subrole: subrole),
                "name": title,
                "app": owner,
                "frame": ["x": position.x, "y": position.y, "width": size.width, "height": size.height],
            ]
        } catch {
            let failure = error as? Failure ?? .failed
            return failure == .denied || !trusted() ? deniedError(asked: asked()) : ["error": failure.rawValue]
        }
    }

    private static let subroles = [
        kAXSecureTextFieldSubrole: "textbox", kAXSearchFieldSubrole: "searchbox",
        NSAccessibility.Subrole.tabButtonSubrole.rawValue: "tab", NSAccessibility.Subrole.textLink.rawValue: "link",
        kAXToggleSubrole: "button", kAXOutlineRowSubrole: "treeitem", kAXSwitchSubrole: "switch",
        kAXSortButtonSubrole: "button", kAXToolbarButtonSubrole: "button",
        kAXDialogSubrole: "dialog", kAXSystemDialogSubrole: "dialog",
        "AXApplicationStatus": "status", "AXApplicationAlert": "alert", "AXApplicationDialog": "dialog",
        "AXApplicationAlertDialog": "alertdialog", "AXLandmarkRegion": "region",
    ]

    private static let roles = [
        kAXApplicationRole: "application", kAXButtonRole: "button", kAXMenuButtonRole: "button",
        kAXPopUpButtonRole: "combobox", kAXDisclosureTriangleRole: "button",
        NSAccessibility.Role.link.rawValue: "link", kAXRadioButtonRole: "radio", kAXCheckBoxRole: "checkbox",
        kAXTabGroupRole: "tablist", kAXTableRole: "table", kAXRowRole: "row", kAXOutlineRole: "tree",
        kAXScrollBarRole: "scrollbar", kAXRadioGroupRole: "radiogroup", kAXListRole: "list",
        kAXGroupRole: "group", kAXComboBoxRole: "combobox", kAXSliderRole: "slider",
        kAXBusyIndicatorRole: "progressbar", kAXIncrementorRole: "spinbutton",
        kAXProgressIndicatorRole: "progressbar", kAXToolbarRole: "toolbar",
        kAXTextFieldRole: "textbox", kAXTextAreaRole: "textbox", kAXHeadingRole: "heading",
        kAXMenuBarRole: "menubar", kAXMenuBarItemRole: "menuitem", kAXMenuRole: "menu", kAXMenuItemRole: "menuitem",
        kAXSplitterRole: "separator", kAXImageRole: "img", kAXHelpTagRole: "tooltip", kAXGridRole: "grid",
        kAXRelevanceIndicatorRole: "meter", kAXLevelIndicatorRole: "meter", kAXCellRole: "cell", kAXSheetRole: "dialog",
    ]
}
#endif
