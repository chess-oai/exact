import CExact
import Foundation
import ExactKit

typealias NativeEventFn = @convention(c) (UnsafeMutableRawPointer?, UInt32, UInt32, UnsafePointer<UInt8>?, UInt32) -> Void
typealias NativeReplyFn = @convention(c) (UnsafeMutableRawPointer?, UInt32, UInt32, UInt32, UnsafePointer<UInt8>?, UInt32) -> Void

struct NativeFailure: Error {
    let state: String, message: String
    /// The loader refused a file that is there: the build is broken (a
    /// library it links is not in the bundle), not skewed (LLP 1024 D8.3).
    var unloadable = false
}

/// The loaded table: the roster and the entries, read once.
final class NativeTable {
    static let major: UInt32 = 5
    /// The hatch words the module handles, or nil for one that does not say.
    var hatchWords: Set<String>?
    /// The modules' extensions the artifact composes (LLP 1133.001 D4).
    var extensions: [String] = []
    /// The module reads `app.onLine` through the host table's `on_line`
    /// (its roster's `facts`); an older module reads only the app facts.
    var asksOnLine = false
    static let size: UInt32 = 104
    typealias CreateFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, UnsafePointer<UInt8>?, UInt32, NativeEventFn?, NativeReplyFn?, UnsafeMutableRawPointer?, UInt32, UnsafeMutablePointer<UInt8>?, UInt32) -> UnsafeMutableRawPointer?
    typealias CreateViewFn = @convention(c) (UnsafeMutableRawPointer?, UInt64, UnsafePointer<UInt8>?, UInt32, UnsafePointer<UInt8>?, UInt32, NativeEventFn?, NativeReplyFn?, UnsafeMutableRawPointer?, UInt32, UnsafeMutablePointer<UInt8>?, UInt32) -> UnsafeMutableRawPointer?
    typealias ViewFn = @convention(c) (UnsafeMutableRawPointer?) -> UnsafeMutableRawPointer?
    typealias SetFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, UnsafeMutablePointer<UInt8>?, UInt32) -> Int32
    typealias SnapshotFn = @convention(c) (UnsafeMutableRawPointer?, UInt32) -> Void
    typealias DestroyFn = @convention(c) (UnsafeMutableRawPointer?) -> Void
    typealias ReuseFn = @convention(c) (UnsafeMutableRawPointer?) -> Int32
    typealias AbiFn = @convention(c) () -> UnsafeRawPointer?
    typealias ChangedFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32) -> Void
    typealias NowFn = @convention(c) (UnsafeMutableRawPointer?) -> Double
    typealias AnswerFn = @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafePointer<UInt8>?, Int) -> Void
    typealias ModuleCreateFn = @convention(c) (UnsafePointer<UInt8>?, UInt32, UnsafeMutableRawPointer?, ChangedFn?, NowFn?, UnsafeMutablePointer<UInt8>?, UInt32) -> UnsafeMutableRawPointer?
    typealias ModuleDestroyFn = @convention(c) (UnsafeMutableRawPointer?) -> Void
    typealias ModuleLaterFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int, UnsafeMutableRawPointer?, AnswerFn?) -> Void
    typealias ModuleLaterGenFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int, UInt64, UnsafeMutableRawPointer?, AnswerFn?) -> Void
    typealias QuitDoneFn = @convention(c) (UnsafeMutableRawPointer?) -> Void
    typealias WillQuitFn = @convention(c) (UnsafeMutableRawPointer?, UnsafeMutableRawPointer?, QuitDoneFn?) -> Void

    let path: String
    let roster: [String: [String: Any]]
    let create: CreateFn
    let platformView: ViewFn
    let setProps: SetFn
    let snapshot: SnapshotFn?
    let destroy: DestroyFn
    let moduleCreate: ModuleCreateFn
    let moduleDestroy: ModuleDestroyFn
    let moduleLater: ModuleLaterFn
    let moduleCall: ModuleLaterFn
    var prepareForReuse: ReuseFn?
    /// The hatches (LLP 1075.003 §3.2), in a table of 144 bytes or more.
    var connect: HatchConnectFn?, navigationHatch: HatchNavigationFn?, routeHatch: HatchRouteFn?
    /// Tabs and native screens, in a table of 168 bytes or more.
    var tabsHatch: HatchTabsFn?, tabContainerHatch: HatchTabContainerFn?, platformController: ViewFn?
    /// A view's safe-area declaration (LLP 1123 D15), in a table of 272 bytes or more.
    var safeArea: ViewFn?
    /// `module_later` with the runner generation beside the untouched body, in a table of 280 bytes or more.
    var moduleLaterGen: ModuleLaterGenFn?
    /// Hatched nodes (LLP 1075.003.000), in a table of 176 bytes or more;
    /// the window toolbar's hatch (macOS), in one of 184 or more.
    var elementHatch: HatchElementFn?, toolbarHatch: HatchToolbarFn?
    /// The app and window scopes (LLP 1075.003.000.001 §2.1), in a table of 200 bytes or more.
    var appHatch: HatchAppFn?, windowHatch: HatchWindowFn?
    /// The frame clock's callback (§2.4), in a table of 208 bytes or more.
    var tickHatch: HatchTickFn?
    /// The quit's work (macOS), in a table of 216 bytes or more.
    var willQuit: WillQuitFn?
    /// The bindings' moved inputs (LLP 1121 D12), in one of 224 or more.
    var forma: ModuleDestroyFn?
    /// `create` with the node's id (LLP 1133.008 D8 item 1), in one of 232 or more.
    var createView: CreateViewFn?
    /// The authenticator entry (LLP 1133.010 D13), in one of 240 or more.
    var authenticate: PresenceAuthenticateFn?
    /// A package picture (LLP 1133.019 D11 item 1), in one of 248 or more.
    var image: PackageImageFn?
    typealias BindingsFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Void
    var bindings: BindingsFn?
    /// The session's root view for packages (LLP 1133.027 D17 item 3), in one of 256 or more.
    var sessionView: SessionViewFn?
    typealias SessionViewFn = @convention(c) (UnsafeMutableRawPointer?, UnsafeMutableRawPointer?) -> Void
    var agentInput: SetFn?
    var focusTarget: ViewFn?

    private init(path: String, roster: [String: [String: Any]], create: @escaping CreateFn, platformView: @escaping ViewFn,
                 setProps: @escaping SetFn, snapshot: SnapshotFn?, destroy: @escaping DestroyFn,
                 moduleCreate: @escaping ModuleCreateFn, moduleDestroy: @escaping ModuleDestroyFn, moduleLater: @escaping ModuleLaterFn, moduleCall: @escaping ModuleLaterFn) {
        self.path = path; self.roster = roster; self.create = create; self.platformView = platformView
        self.setProps = setProps; self.snapshot = snapshot; self.destroy = destroy
        self.moduleCreate = moduleCreate; self.moduleDestroy = moduleDestroy; self.moduleLater = moduleLater; self.moduleCall = moduleCall
    }

    static func load(path: String) -> Result<NativeTable, NativeFailure> {
        guard FileManager.default.fileExists(atPath: path) else {
            return .failure(NativeFailure(state: "unavailable", message: "no module artifact at \(path)"))
        }
        guard let library = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            return .failure(NativeFailure(state: "unavailable", message: "dlopen \(path): \(String(cString: dlerror()))", unloadable: true))
        }
        // Never dlclosed, even on refusal: nothing in v1 unloads (D5).
        guard let entry = dlsym(library, "exact_native_abi"),
              let table = unsafeBitCast(entry, to: AbiFn.self)()
        else { return .failure(NativeFailure(state: "unavailable", message: "\(path) exports no exact_native_abi table")) }
        return read(table, path: path)
    }

    /// A table in memory: the artifact's, or a test's.
    static func read(_ table: UnsafeRawPointer, path: String) -> Result<NativeTable, NativeFailure> {
        let major = table.load(as: UInt32.self), size = table.load(fromByteOffset: 4, as: UInt32.self)
        guard major == 4 || major == NativeTable.major else {
            return .failure(NativeFailure(state: "unavailable", message: "module ABI \(major), host ABI \(NativeTable.major)"))
        }
        guard size >= NativeTable.size else { return .failure(NativeFailure(state: "unavailable", message: "module table of \(size) bytes, host needs \(NativeTable.size)")) }
        func pointer(_ offset: Int) -> UnsafeRawPointer? { table.load(fromByteOffset: offset, as: UnsafeRawPointer?.self) }
        guard let rosterText = pointer(8).map({ String(cString: $0.assumingMemoryBound(to: CChar.self)) }),
              var roster = try? JSONSerialization.jsonObject(with: Data(rosterText.utf8)) as? [String: [String: Any]]
        else { return .failure(NativeFailure(state: "unavailable", message: "\(path): unreadable roster")) }
        // The hatch words the module was built to handle, under a key no tag
        // can take (LLP 1075.003.000.001 §4.3); an older module names none.
        let hatches = roster.removeValue(forKey: "hatches")
        let hatchWords = (hatches?["words"] as? [String]).map(Set.init)
        let declaresTabContainer = hatches?["tabContainer"] as? Bool
        let extensions = roster.removeValue(forKey: "extensions")?["names"] as? [String] ?? []
        let asksOnLine = roster.removeValue(forKey: "facts")?["onLine"] as? String == "asks"
        guard let create = pointer(16), let view = pointer(24), let set = pointer(32), let destroy = pointer(48),
              let moduleCreate = pointer(72), let moduleDestroy = pointer(80), let moduleLater = pointer(88),
              let moduleCall = pointer(96) else {
            return .failure(NativeFailure(state: "unavailable", message: "\(path): the table lacks a required entry"))
        }
        let loaded = NativeTable(
            path: path, roster: roster, create: unsafeBitCast(create, to: CreateFn.self),
            platformView: unsafeBitCast(view, to: ViewFn.self), setProps: unsafeBitCast(set, to: SetFn.self),
            snapshot: pointer(40).map { unsafeBitCast($0, to: SnapshotFn.self) },
            destroy: unsafeBitCast(destroy, to: DestroyFn.self),
            moduleCreate: unsafeBitCast(moduleCreate, to: ModuleCreateFn.self),
            moduleDestroy: unsafeBitCast(moduleDestroy, to: ModuleDestroyFn.self),
            moduleLater: unsafeBitCast(moduleLater, to: ModuleLaterFn.self),
            moduleCall: unsafeBitCast(moduleCall, to: ModuleLaterFn.self))
        loaded.hatchWords = hatchWords
        loaded.extensions = extensions
        loaded.asksOnLine = asksOnLine
        loaded.agentInput = pointer(64).map { unsafeBitCast($0, to: SetFn.self) }
        loaded.focusTarget = size >= 120 ? pointer(112).map { unsafeBitCast($0, to: ViewFn.self) } : nil
        loaded.prepareForReuse = size >= 112 ? pointer(104).map { unsafeBitCast($0, to: ReuseFn.self) } : nil
        if size >= 144 {
            loaded.connect = pointer(120).map { unsafeBitCast($0, to: HatchConnectFn.self) }
            loaded.navigationHatch = pointer(128).map { unsafeBitCast($0, to: HatchNavigationFn.self) }
            loaded.routeHatch = pointer(136).map { unsafeBitCast($0, to: HatchRouteFn.self) }
        }
        if size >= 168 {
            loaded.tabsHatch = pointer(144).map { unsafeBitCast($0, to: HatchTabsFn.self) }
            loaded.tabContainerHatch = declaresTabContainer == false ? nil : pointer(152).map { unsafeBitCast($0, to: HatchTabContainerFn.self) }
            loaded.platformController = pointer(160).map { unsafeBitCast($0, to: ViewFn.self) }
        }
        if size >= 176 { loaded.elementHatch = pointer(168).map { unsafeBitCast($0, to: HatchElementFn.self) } }
        if size >= 184 { loaded.toolbarHatch = pointer(176).map { unsafeBitCast($0, to: HatchToolbarFn.self) } }
        if size >= 200 {
            loaded.appHatch = pointer(184).map { unsafeBitCast($0, to: HatchAppFn.self) }
            loaded.windowHatch = pointer(192).map { unsafeBitCast($0, to: HatchWindowFn.self) }
        }
        if size >= 208 { loaded.tickHatch = pointer(200).map { unsafeBitCast($0, to: HatchTickFn.self) } }
        if size >= 216 { loaded.willQuit = pointer(208).map { unsafeBitCast($0, to: WillQuitFn.self) } }
        if size >= 224 { loaded.forma = pointer(216).map { unsafeBitCast($0, to: ModuleDestroyFn.self) } }
        if size >= 232 { loaded.createView = pointer(224).map { unsafeBitCast($0, to: CreateViewFn.self) } }
        if size >= 240 { loaded.authenticate = pointer(232).map { unsafeBitCast($0, to: PresenceAuthenticateFn.self) } }
        if size >= 248 { loaded.image = pointer(240).map { unsafeBitCast($0, to: PackageImageFn.self) } }
        if size >= 256 { loaded.sessionView = pointer(248).map { unsafeBitCast($0, to: SessionViewFn.self) } }
        if size >= 264 { loaded.bindings = pointer(256).map { unsafeBitCast($0, to: BindingsFn.self) } }
        if size >= 272 { loaded.safeArea = pointer(264).map { unsafeBitCast($0, to: ViewFn.self) } }
        if size >= 280 { loaded.moduleLaterGen = pointer(272).map { unsafeBitCast($0, to: ModuleLaterGenFn.self) } }
        return .success(loaded)
    }
}
