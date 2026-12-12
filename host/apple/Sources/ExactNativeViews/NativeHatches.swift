// The host's side of the module hatches (@ref LLP 1075.003 §3.2): the app's
// one module receives Exact's own UIKit objects at defined moments — a
// navigation controller when Exact builds it, a route when its controller
// is built, changed and ended — and acts back by clicking an authored
// control. The module side, its handles and the table's entries are
// `host/apple/modules/ExactNativeModule.swift`; NativeModule.swift reads the
// table. Every call is on the main thread and named in the journal, so
// `logs` shows what app code ran. macOS projects no routes, so its route
// and tab hatches never run there (§3.11); `element` runs on both (LLP
// 1075.003.000, ElementHatches.swift).
//
// The host's table, handed to the module once (`module_connect`):
//
//    0  u32 size                208
//    8  resolve(host, routeKey, keyLen, id, idLen) → node (0: none)
//   16  act(host, node, action) → 0 done   action 0 click, 1 focus, 2 blur
//   24  log(host, text, len)
//   32  delegate(host, controller, object)  the app's delegate for a
//        controller whose own slot Exact keeps (nil clears it)
//   40  toolbar_item(host, toolbar, item)    an item the app adds after
//        Exact's to the window toolbar (macOS, LLP 1075.003.000 §3.7)
//   56  input(host, node, text, len) → 0 queued: an authored text field's
//        whole value, as a person's typing would leave it (LLP
//        1075.003.000.001 §2.5); queued like `act`
//   80  owns(…), 88 parts(…): regions and parts (§3.4, §3.5, HatchRegions.swift)
//   64  frames(host, token, on), 72 after(host, token, ms): the frame
//        clock (LLP 1075.003.000.001 §2.4, HatchClock.swift)
//   48  diagnostics → { u32 size 16; 8 record(…) }, or nil in a production
//        bake: what hatch code says of itself (LLP 1075.003.000.001 §3.2,
//        HatchDiagnostics.swift). `record` may be called on any thread.
//   96  forma(host, view, request, len, out, cap) → length (ExactForma.swift)
//  104  null, reserved: later entries keep their offsets
//  112  on_line(host) → 1 online, 0 offline, 2 not answered (off main, or a
//        destroyed session): `app.onLine`, read when the module asks, so
//        the path monitor starts only then (PageFacts)
//  120  audio_claim(host, mode, len, options, background, event, ctx) → claim
//  128  audio_release(host, claim): a package capture's claim on the audio
//        session (LLP 1133.009 D7, AudioSession.swift)
//  136  picture(host, kind, source, len): a package picture changed (0) or
//        was revoked (1) (LLP 1133.019 D11 item 1, PackagePictures.swift)
//  144  surface_has(host, name, len) → 1 when the session places a canvas
//        of that surface, else 0
//  152  surface_sensor(host, surface, len, sensor, len, values, count,
//        dropped, at, ended): a package's sample for that surface's canvas
//        input, or its end (LLP 1133.013 D6, CanvasesHost's `SensorRings`)
//  160  invoke(host, body, len, reply, ctx): a package's call of the app's
//        handler (LLP 1133.016 D15 item 1), answered once through
//        `reply(ctx, answer, len)` with the runner's JSON
//  168  arrangement(host, node, controller): arrange authored siblings, or restore their layout
//  176  service(host, module, moduleLen, json, len, ctx, reply): a module's
//        service query (`ExactServices.query`); replies once on any thread,
//        with len 0 for no answer
//  184  after_coalescing(host, token, ms): refresh at the next clock instant
//        at or past the deadline, without adding a seek stop (HatchClock.swift)
//  192  tab_intent(host, kind, text, len) → 0 queued: an intent of a tab
//        container the app owns (LLP 1075.003 §3.6), kind 0 Back, 1 open the
//        URL `text`, 2 select the tab whose index is `text`; queued like `act`
//  200  content_scroll(host, controller) → borrowed UIScrollView *: a live
//        route controller's content scroll view now, the one a status-bar tap
//        scrolls while the route is active, or nil (`ExactRoute.contentScrollView`)
//
// `host` is the session's runtime handle, as for `changed` and `now`: a
// destroyed session's is answered with nothing. Service queries use the
// process registry and do not require a live session.
import CExact
#if os(iOS) || os(tvOS)
import AVFoundation
#endif
import Foundation
import ExactAudioHost
import ExactFormaBinding
import ExactKit
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The module's hatch entries (NativeModule.swift reads them from its table).
typealias HatchConnectFn = @convention(c) (UnsafeMutableRawPointer?, UnsafeRawPointer?) -> Void
typealias HatchNavigationFn = @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafeMutableRawPointer?, UInt32) -> UInt32
typealias HatchRouteFn = @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafeMutableRawPointer?, UnsafeMutableRawPointer?, UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32) -> Void
typealias HatchTabsFn = @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafeMutableRawPointer?, UInt32) -> Void
typealias HatchTabContainerFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, UnsafePointer<UnsafeMutableRawPointer?>?, UInt32) -> UnsafeMutableRawPointer?
typealias HatchElementFn = @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafeMutableRawPointer?, UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32) -> UInt32
typealias HatchToolbarFn = @convention(c) (UnsafeMutableRawPointer?, UnsafeMutableRawPointer?, UnsafeMutableRawPointer?) -> Void

private typealias HatchResolveFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, UnsafePointer<UInt8>?, UInt32) -> UInt32
private typealias HatchActFn = @convention(c) (UnsafeMutableRawPointer?, UInt32, UInt32) -> Int32
private typealias HatchLogFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32) -> Void
private typealias HatchDelegateFn = @convention(c) (UnsafeMutableRawPointer?, UnsafeMutableRawPointer?, UnsafeMutableRawPointer?) -> Void

private func hatchText(_ bytes: UnsafePointer<UInt8>?, _ length: UInt32) -> String {
    bytes.map { String(decoding: UnsafeBufferPointer(start: $0, count: Int(length)), as: UTF8.self) } ?? ""
}

private func hatchSession(_ host: UnsafeMutableRawPointer?) -> ExactSession? {
    guard Thread.isMainThread else { return nil }
    return ExactSession.session(for: ExactRuntime(UInt(bitPattern: host)))
}

private let hatchResolve: HatchResolveFn = { host, key, keyLength, id, idLength in
    #if os(iOS) || os(tvOS)
    hatchSession(host)?.presenter.resolveRoute(hatchText(key, keyLength), id: hatchText(id, idLength)) ?? 0
    #else
    0
    #endif
}

private let hatchContentScroll: @convention(c) (UnsafeMutableRawPointer?, UnsafeMutableRawPointer?) -> UnsafeMutableRawPointer? = { host, controller in
    #if os(iOS) || os(tvOS)
    guard let controller else { return nil }
    let route = Unmanaged<UIViewController>.fromOpaque(controller).takeUnretainedValue()
    return hatchSession(host)?.presenter.routeContentScrollView(of: route).map { Unmanaged.passUnretained($0).toOpaque() }
    #else
    nil
    #endif
}

private let hatchAct: HatchActFn = { host, node, action in
    hatchSession(host)?.presenter.hatchElements?.act(node, action) == true ? 0 : 1
}

private typealias HatchInputFn = @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafePointer<UInt8>?, UInt32) -> Int32
private let hatchInputText: HatchInputFn = { host, node, bytes, length in
    hatchSession(host)?.presenter.hatchElements?.input(node, hatchText(bytes, length)) == true ? 0 : 1
}

private let hatchTabIntent: HatchInputFn = { host, kind, bytes, length in
    #if os(iOS) || os(tvOS)
    hatchSession(host)?.presenter.tabIntent(kind, hatchText(bytes, length)) == true ? 0 : 1
    #else
    1
    #endif
}

private typealias HatchFramesFn = @convention(c) (UnsafeMutableRawPointer?, UInt64, Int32) -> Void
private typealias HatchAfterFn = @convention(c) (UnsafeMutableRawPointer?, UInt64, Double) -> Void
private let hatchFrames: HatchFramesFn = { host, token, on in hatchSession(host)?.nativeViews?.hatchClock.frames(token, on: on != 0) }
private let hatchAfter: HatchAfterFn = { host, token, ms in hatchSession(host)?.nativeViews?.hatchClock.after(token, ms: ms) }
private let hatchAfterCoalescing: HatchAfterFn = { host, token, ms in
    hatchSession(host)?.nativeViews?.hatchClock.after(token, ms: ms, coalescing: true)
}

private typealias HatchArrangementFn = @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafeMutableRawPointer?) -> Int32
private let hatchArrangement: HatchArrangementFn = { host, node, object in
    #if os(iOS)
    if #available(iOS 27.1, *), let presenter = hatchSession(host)?.presenter {
        let controller = object.map { Unmanaged<AnyObject>.fromOpaque($0).takeUnretainedValue() }
        guard object == nil || controller is UIArrangementViewController else { return 1 }
        return presenter.setArrangement(node, controller: controller as? UIArrangementViewController) ? 0 : 1
    }
    return 1
    #else
    return 1
    #endif
}

private typealias HatchOwnsFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, UInt32, UInt32, UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, UInt32) -> Int32
private typealias HatchPartsFn = @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafePointer<UInt8>?, UInt32, UnsafePointer<UnsafeMutableRawPointer?>?, UInt32) -> Int32
private let hatchOwns: HatchOwnsFn = { host, scope, scopeLength, node, kind, object, what, whatLength, flags in
    guard let regions = hatchSession(host)?.presenter.hatchElements?.regions else { return 1 }
    let bound = object.map { Unmanaged<AnyObject>.fromOpaque($0).takeUnretainedValue() }
    return regions.owns(scope: hatchText(scope, scopeLength), node: node, kind: kind, object: bound, what: hatchText(what, whatLength), surface: flags & 1 != 0) ? 0 : 1
}
private let hatchParts: HatchPartsFn = { host, node, json, length, views, count in
    guard let elements = hatchSession(host)?.presenter.hatchElements, let json,
          let rows = try? JSONSerialization.jsonObject(with: Data(bytes: json, count: Int(length))) as? [[String: String]], rows.count == Int(count) else { return 1 }
    let word = elements.presenter.views[node]?.props["hatch"] ?? ""
    let list = rows.enumerated().map { index, row in
        HatchRegions.Part(id: row["id"] ?? "", role: row["role"] ?? "", label: row["label"] ?? "",
                          view: views?[index].map { Unmanaged<AnyObject>.fromOpaque($0).takeUnretainedValue() } as? PlatformView)
    }
    return elements.regions.setParts(node: node, scope: "element \(word)", list) ? 0 : 1
}

typealias HatchOnLineFn = @convention(c) (UnsafeMutableRawPointer?) -> UInt32
let hatchOnLine: HatchOnLineFn = { host in
    guard hatchSession(host) != nil else { return 2 }
    return PageFacts.onLine ? 1 : 0
}

/// A package's capture claims the audio session (LLP 1133.009 D7): its
/// mode's name, `AVAudioSession.CategoryOptions` by bit (ExactExtensions.swift
/// `AudioClaims.options`), whether it may run in the background, and where
/// the owner's events go. 0 when the session would not activate. The Mac has
/// no session: a claim there composes nothing and hears nothing.
typealias HatchAudioEventFn = @convention(c) (UnsafeMutableRawPointer?, UInt32) -> Void
typealias HatchAudioClaimFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, UInt64, UInt32, HatchAudioEventFn, UnsafeMutableRawPointer?) -> UInt64
typealias HatchAudioReleaseFn = @convention(c) (UnsafeMutableRawPointer?, UInt64) -> Void
nonisolated(unsafe) private var macClaims: UInt64 = 0
private let hatchAudioClaim: HatchAudioClaimFn = { host, mode, length, options, background, event, context in
    let word = hatchText(mode, length)
    // `speech-<type>` is a queue's speech claim (LLP 1133.012 D4), not a capture's.
    if word.hasPrefix("speech-") {
        let type = String(word.dropFirst("speech-".count))
        hatchSession(host)?.log("audio session: claimed for speech (\(type))")
        #if os(iOS) || os(tvOS)
        guard AudioSession.spokenTypes.contains(type) else { return 0 }
        let id = AudioSession.claimSpeech(type: type) { code in event(context, code) }
        if id == 0 { hatchSession(host)?.log("audio session: the speech claim was refused (the session would not activate)") }
        else if AudioSession.spoken != type { hatchSession(host)?.log("audio session: speech plays in the session as it stands (\(AudioSession.spoken ?? "not a speech configuration")); \(type) waits for a boundary") }
        return id
        #else
        macClaims += 1
        return macClaims
        #endif
    }
    // A call's claim, and the system's activation of the calls' session (LLP 1133.033 D10).
    if word.hasPrefix("call-") {
        #if os(iOS) || os(tvOS)
        switch word {
        case "call-voice", "call-video":
            hatchSession(host)?.log("audio session: claimed by a call (\(word))")
            return AudioSession.claimCall(video: word == "call-video") { code in event(context, code) }
        case "call-activated", "call-deactivated":
            hatchSession(host)?.log("audio session: the system \(word == "call-activated" ? "activated" : "deactivated") the calls' session")
            AudioSession.callActivated(word == "call-activated")
        default: break
        }
        #endif
        return 0
    }
    hatchSession(host)?.log("audio session: claimed by a capture\(word.isEmpty ? "" : " (mode \(word))")")
    #if os(iOS) || os(tvOS)
    // Map `AudioClaims.options` in declaration order to `CategoryOptions` raw values.
    // Default to a headset microphone and, on iOS, the speaker.
    let raw: [UInt] = [0x1, 0x2, 0x4, 0x20, 0x8, 1 << 19, 1 << 18, 0x80]
    let chosen = raw.indices.filter { options & (1 << UInt64($0)) != 0 }.reduce(UInt(0)) { $0 | raw[$1] }
    let modes: [String: AVAudioSession.Mode] = ["default": .default, "measurement": .measurement, "voiceChat": .voiceChat, "videoChat": .videoChat, "videoRecording": .videoRecording]
    #if os(iOS)
    let defaults: AVAudioSession.CategoryOptions = [.defaultToSpeaker, .allowBluetoothHFP]
    #else
    let defaults: AVAudioSession.CategoryOptions = [.allowBluetoothHFP]
    #endif
    let id = AudioSession.claimCapture(mode: modes[word] ?? .default, options: options == 0 ? defaults : AVAudioSession.CategoryOptions(rawValue: chosen),
                                       background: background != 0, deferred: true,
                                       failure: { hatchSession(host)?.log("audio session: capture activation failed: \($0 as NSError)") }) { code in event(context, code) }
    if id == 0 { hatchSession(host)?.log("audio session: the capture's claim was refused (the session would not activate)") }
    return id
    #else
    macClaims += 1
    return macClaims
    #endif
}
private let hatchAudioRelease: HatchAudioReleaseFn = { host, id in
    #if os(iOS) || os(tvOS)
    if AudioSession.isSpeech(id) {
        hatchSession(host)?.log("audio session: a speech claim released")
        return AudioSession.releaseSpeech(id)
    }
    #endif
    #if os(iOS) || os(tvOS)
    if AudioSession.isCall(id) {
        hatchSession(host)?.log("audio session: a call's claim released")
        return AudioSession.releaseCall(id)
    }
    #endif
    hatchSession(host)?.log("audio session: a claim released")
    #if os(iOS) || os(tvOS)
    AudioSession.releaseCapture(id)
    #endif
}

/// A package feeds a canvas (LLP 1133.013 D6): whether the session places
/// one of the surface, and each sample written into its input, which the
/// canvases drain once a display frame. Main thread.
typealias HatchSurfaceHasFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32) -> UInt32
typealias HatchSurfaceSensorFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, UnsafePointer<UInt8>?, UInt32,
                                                 UnsafePointer<Double>?, UInt32, UInt32, Double, UInt32) -> Void
private let hatchSurfaceHas: HatchSurfaceHasFn = { host, name, length in
    hatchSession(host)?.canvases.hasSurface(hatchText(name, length)) == true ? 1 : 0
}
private let hatchSurfaceSensor: HatchSurfaceSensorFn = { host, surface, surfaceLength, sensor, sensorLength, values, count, dropped, at, ended in
    let v = values.map { Array(UnsafeBufferPointer(start: $0, count: Int(min(count, 4)))) } ?? []
    hatchSession(host)?.canvases.sensorWrite(hatchText(surface, surfaceLength), hatchText(sensor, sensorLength), v,
                                             dropped: Int(dropped), at: at, ended: ended != 0)
}
/// A package's call of the app's handler: the runner admits and runs it, and
/// answers through `reply` once.
typealias HatchInvokeFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, ExactInvokeReply, UnsafeMutableRawPointer?) -> Void
private let hatchInvoke: HatchInvokeFn = { host, bytes, length, reply, context in
    guard let session = hatchSession(host) else {
        let ended = Array("{\"error\":\"InvalidStateError\",\"message\":\"the session has ended\"}".utf8)
        return ended.withUnsafeBufferPointer { reply(context, $0.baseAddress, UInt32($0.count)) }
    }
    session.runtime.invokeModule(hatchText(bytes, length), reply: reply, ctx: context)
}

private let hatchLog: HatchLogFn = { host, bytes, length in
    hatchSession(host)?.log("hatch \(hatchText(bytes, length))")
}

private let hatchDelegate: HatchDelegateFn = { host, controller, object in
    guard let controller, let session = hatchSession(host) else { return }
    let delegate = object.map { Unmanaged<AnyObject>.fromOpaque($0).takeUnretainedValue() }
    #if os(iOS) || os(tvOS)
    session.presenter.setNavigationAppDelegate(Unmanaged<AnyObject>.fromOpaque(controller).takeUnretainedValue(), delegate)
    #else
    guard Unmanaged<AnyObject>.fromOpaque(controller).takeUnretainedValue() === session.presenter.windowToolbar else { return }
    session.presenter.setToolbarAppDelegate(delegate as? NSToolbarDelegate)
    #endif
}

private let hatchToolbarItem: HatchToolbarFn = { host, toolbar, item in
    #if os(macOS)
    guard let toolbar, let item, let session = hatchSession(host),
          Unmanaged<AnyObject>.fromOpaque(toolbar).takeUnretainedValue() === session.presenter.windowToolbar,
          let added = Unmanaged<AnyObject>.fromOpaque(item).takeUnretainedValue() as? NSToolbarItem else { return }
    session.presenter.addToolbarAppItem(added)
    #endif
}

private typealias HatchFormaFn = @convention(c) (UnsafeMutableRawPointer?, UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, UnsafeMutablePointer<UInt8>?, UInt32) -> UInt32

/// `forma(host, view, request, len, out, cap) → len` (LLP 1121 D12): a
/// native module's `ExactForma`. `request` is `{"names": [..]}`, and since
/// stage 6 G optionally `"lengths"`, `"numbers"` and `"fonts"` lists; the
/// answer, `{"inputs", "colors": {name: [[r, g, b, a] × 8] | null}}`, with
/// `"lengths"` and `"numbers"` maps of numbers and a `"fonts"` map of
/// `{size, name, weight, italic, system, design}` (the face's PostScript
/// name, which the library opens at the weight as the host draws it, or for
/// a system stack, which no name opens, the system font at the weight in
/// its design) where asked, each colour
/// resolved for the eight sides a view draws in (bit 0 dark, bit 1 more
/// contrast, bit 2 elevated) under the view's tint, as extended sRGB
/// (0–1, past it for a wide colour), as the library cannot read a row's
/// value; `inputs` folds that tint in. Written into `out` when `cap` holds
/// it; its length either way.
private let hatchForma: HatchFormaFn = { host, view, request, length, out, cap in
    guard let session = hatchSession(host), let request,
          let asked = try? JSONSerialization.jsonObject(with: Data(bytes: request, count: Int(length))) as? [String: Any] else { return 0 }
    let at = view.map { Unmanaged<PlatformView>.fromOpaque($0).takeUnretainedValue() }
    guard let reply = Formas.hatchReply(session, view: at, asked: asked) else { return 0 }
    guard let data = try? JSONSerialization.data(withJSONObject: reply) else { return 0 }
    if let out, data.count <= Int(cap) { data.copyBytes(to: out, count: data.count) }
    return UInt32(data.count)
}

private typealias HatchPictureFn = @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafePointer<UInt8>?, UInt32) -> Void
private let hatchPicture: HatchPictureFn = { host, kind, bytes, length in
    let source = hatchText(bytes, length)
    // From any thread: the loader is the main thread's.
    let apply = {
        guard let session = hatchSession(host) else { return }
        if kind == 1 { session.rasters?.revokePicture(source) }
        else {
            session.rasters?.pictureChanged(source)
            session.presenter.canvas2d.pictureChanged(source)
        }
    }
    if Thread.isMainThread { apply() } else { DispatchQueue.main.async(execute: apply) }
}

/// Queries a loaded service and returns its JSON answer to the app module.
private let hatchService: @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, UnsafePointer<UInt8>?, UInt32, UnsafeMutableRawPointer?,
                                          @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32) -> Void) -> Void = { _, module, moduleLength, json, length, context, reply in
    let name = hatchText(module, moduleLength)
    let request = json.flatMap { (try? JSONSerialization.jsonObject(with: Data(bytes: $0, count: Int(length)))) as? [String: Any] } ?? [:]
    ExactServices.query(name, request) { answer in
        guard let answer, let data = try? JSONSerialization.data(withJSONObject: answer) else { return reply(context, nil, 0) }
        data.withUnsafeBytes { reply(context, $0.bindMemory(to: UInt8.self).baseAddress, UInt32(data.count)) }
    }
}

/// Thread-safe per-session resolver registry for `ExactModuleContext.asset(_:)` (LLP 1067.001 D4).
private let hatchAssetLock = NSLock()
private var hatchAssetResolvers: [UInt: (String, Bool) -> URL?] = [:]

package func registerHatchAssetResolver(host: UnsafeMutableRawPointer?, resolve: @escaping (String, Bool) -> URL?) {
    let key = UInt(bitPattern: host)
    guard key != 0 else { return }
    hatchAssetLock.withLock { hatchAssetResolvers[key] = resolve }
}

package func unregisterHatchAssetResolver(host: UnsafeMutableRawPointer?) {
    let key = UInt(bitPattern: host)
    guard key != 0 else { return }
    _ = hatchAssetLock.withLock { hatchAssetResolvers.removeValue(forKey: key) }
}

/// Per-session `asset(_:)` lookup (LLP 1067.001 D1, D4, D5): keeps each update a file came from until `end()`.
package final class SessionAssets {
    private let host: UnsafeMutableRawPointer
    private let lock = NSLock()
    private var kept: [ObjectIdentifier: AssetResolver] = [:]

    package init(app: ExactApp, host: UnsafeMutableRawPointer) {
        self.host = host
        registerHatchAssetResolver(host: host) { [weak self, weak app] name, exact in
            guard let self, let resolver = app?.resolver,
                  let url = resolver.url(name, maximumBytes: 128 * 1024 * 1024, cacheBytes: false, exact: exact) else { return nil }
            if resolver.isComplete { self.lock.withLock { self.kept[ObjectIdentifier(resolver)] = resolver } }
            return url
        }
    }

    package func end() {
        unregisterHatchAssetResolver(host: host)
        lock.withLock { kept.removeAll() }
    }
}

/// Canonicalize an app module asset path strictly into `assets/<rel>` (LLP 1067.001 D1).
package func canonicalModuleAssetPath(_ raw: String) -> String? {
    let rel = raw.hasPrefix("assets/") ? String(raw.dropFirst(7)) : raw
    guard AssetResolver.validAssetName(rel) else { return nil }
    return "assets/" + rel
}

/// `asset(host, path, len, out, cap) -> len` (LLP 1067.001 D3, D5): resolves a declared asset under
/// `assets/` from the active generation on any thread; writes UTF-8 path into `out` when it fits.
/// A path that begins with a NUL byte is a package's (D5), which the module form never sends: it
/// answers nothing for a URL and, in an embedded or development tree, only a regular file at exactly
/// that spelling, as an update's roster answers.
package typealias HatchAssetFn = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, UInt32, UnsafeMutablePointer<UInt8>?, UInt32) -> UInt32
package let hatchAsset: HatchAssetFn = { host, bytes, length, out, cap in
    guard let bytes, length > 0 else { return 0 }
    let strict = bytes[0] == 0
    let raw = strict ? hatchText(bytes + 1, length - 1) : hatchText(bytes, length)
    guard let name = canonicalModuleAssetPath(raw) else { return 0 }
    // A colon in the first segment makes it a URL's scheme (`data:`, `app:`), not a relative path (RFC 3986 §4.2).
    if strict && name.dropFirst(7).prefix(while: { $0 != "/" }).contains(":") { return 0 }
    let key = UInt(bitPattern: host)
    let resolve = hatchAssetLock.withLock { hatchAssetResolvers[key] }
    guard let url = resolve?(name, strict) else { return 0 }
    let data = Data(url.path.utf8)
    if let out, data.count <= Int(cap) { data.copyBytes(to: out, count: data.count) }
    return UInt32(data.count)
}

/// The host's callbacks, one table for the process: each finds its session
/// by the handle it is called with.
package let hatchHostTable: UnsafeRawPointer = {
    let size = 216
    let t = UnsafeMutableRawPointer.allocate(byteCount: size, alignment: 8)
    t.initializeMemory(as: UInt8.self, repeating: 0, count: size)
    t.storeBytes(of: UInt32(size), as: UInt32.self)
    t.storeBytes(of: unsafeBitCast(hatchResolve, to: UnsafeRawPointer.self), toByteOffset: 8, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchAct, to: UnsafeRawPointer.self), toByteOffset: 16, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchLog, to: UnsafeRawPointer.self), toByteOffset: 24, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchDelegate, to: UnsafeRawPointer.self), toByteOffset: 32, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchToolbarItem, to: UnsafeRawPointer.self), toByteOffset: 40, as: UnsafeRawPointer.self)
    if let diagnostics = HatchDiagnosticsLink.table { t.storeBytes(of: diagnostics, toByteOffset: 48, as: UnsafeRawPointer.self) }
    t.storeBytes(of: unsafeBitCast(hatchInputText, to: UnsafeRawPointer.self), toByteOffset: 56, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchFrames, to: UnsafeRawPointer.self), toByteOffset: 64, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchAfter, to: UnsafeRawPointer.self), toByteOffset: 72, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchOwns, to: UnsafeRawPointer.self), toByteOffset: 80, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchParts, to: UnsafeRawPointer.self), toByteOffset: 88, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchForma, to: UnsafeRawPointer.self), toByteOffset: 96, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchOnLine, to: UnsafeRawPointer.self), toByteOffset: 112, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchAudioClaim, to: UnsafeRawPointer.self), toByteOffset: 120, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchAudioRelease, to: UnsafeRawPointer.self), toByteOffset: 128, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchPicture, to: UnsafeRawPointer.self), toByteOffset: 136, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchSurfaceHas, to: UnsafeRawPointer.self), toByteOffset: 144, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchSurfaceSensor, to: UnsafeRawPointer.self), toByteOffset: 152, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchInvoke, to: UnsafeRawPointer.self), toByteOffset: 160, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchArrangement, to: UnsafeRawPointer.self), toByteOffset: 168, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchService, to: UnsafeRawPointer.self), toByteOffset: 176, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchAfterCoalescing, to: UnsafeRawPointer.self), toByteOffset: 184, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchTabIntent, to: UnsafeRawPointer.self), toByteOffset: 192, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchContentScroll, to: UnsafeRawPointer.self), toByteOffset: 200, as: UnsafeRawPointer.self)
    t.storeBytes(of: unsafeBitCast(hatchAsset, to: UnsafeRawPointer.self), toByteOffset: 208, as: UnsafeRawPointer.self)
    return UnsafeRawPointer(t)
}()

/// Asset-only table used when `EXACT_HATCHES=off`: all UI/clock slots remain zeroed (LLP 1067.001 D4).
package let hatchHostTableOff: UnsafeRawPointer = {
    let size = 216
    let t = UnsafeMutableRawPointer.allocate(byteCount: size, alignment: 8)
    t.initializeMemory(as: UInt8.self, repeating: 0, count: size)
    t.storeBytes(of: UInt32(size), as: UInt32.self)
    t.storeBytes(of: unsafeBitCast(hatchAsset, to: UnsafeRawPointer.self), toByteOffset: 208, as: UnsafeRawPointer.self)
    return UnsafeRawPointer(t)
}()


extension NativeViews {
    var hasTabContainerHatch: Bool { hatchesConnected && tabContainerCall != nil }
    /// `tabs` for Exact's tab container (`built`), or its end.
    func tabsHatch(_ controller: AnyObject?, event: UInt32, index: Int = 0) {
        guard hatchesConnected, let instance, let tabs = tabsCall else { return }
        session?.log("hatch tabs: \(["built", "retired", "the router selected tab \(index) in the app's container", "the app's container retired"][Int(min(event, 3))])")
        timedHatch("tabs", event == 0 ? "built" : event == 2 ? "changed" : "ended") {
            tabs(instance, event, controller.map { Unmanaged.passUnretained($0).toOpaque() }, UInt32(index))
        }
    }

    /// Refresh an app-owned container's click targets without rebuilding its stacks
    func tabNodesChanged(_ nodes: [UInt32]) {
        guard hatchesConnected, let instance, let container = tabContainerCall,
              let json = try? JSONSerialization.data(withJSONObject: ["refresh": true, "nodes": nodes]) else { return }
        timedHatch("tabContainer", "changed") {
            _ = json.withUnsafeBytes { bytes in
                container(instance, bytes.bindMemory(to: UInt8.self).baseAddress, UInt32(json.count), nil, 0)
            }
        }
    }

    /// One hatch call: under the crash breadcrumb, production included (§4.4),
    /// and timed by the session's store in a development build (§3.1).
    func timedHatch<T>(_ scope: String, _ moment: String, site: Int? = nil, counts: Bool = true, _ body: () -> T) -> T {
        if let crumbSlot { HatchBreadcrumb.shared?.push(crumbSlot, name: scope, moment: moment, incarnation: hatchIncarnation) }
        defer { if let crumbSlot { HatchBreadcrumb.shared?.pop(crumbSlot) } }
        guard let store = session?.natives.diagnostics else { return body() }
        return store.timed(scope, moment, site: site, counts: counts, body)
    }

    /// This session's slot in the process's breadcrumb, taken as its hatches
    /// first connect; what earlier runs left is said by the first to connect.
    private func takeBreadcrumb() {
        hatchIncarnation &+= 1
        hatchSites = [:]
        guard crumbSlot == nil, let crumbs = HatchBreadcrumb.shared else { return }
        crumbSlot = crumbs.take(label: session?.label ?? "")
        if crumbSlot == nil { session?.log("hatch: 8 sessions hold the crash breadcrumb's slots; this one runs without one") }
        if !HatchBreadcrumb.reported {
            HatchBreadcrumb.reported = true
            for line in HatchBreadcrumb.lastEnds { session?.log(line) }
        }
    }

    /// `tabContainer`: a container the app owns for these stacks, or nil.
    func tabContainerHatch(names: [String], nodes: [UInt32], selected: Int, controllers: [AnyObject]) -> AnyObject? {
        guard hatchesConnected, let instance, let container = tabContainerCall else { return nil }
        let json = (try? JSONSerialization.data(withJSONObject: ["names": names, "nodes": nodes, "selected": selected])) ?? Data()
        var pointers: [UnsafeMutableRawPointer?] = controllers.map { Unmanaged.passUnretained($0).toOpaque() }
        let made = timedHatch("tabContainer", "built") {
            json.withUnsafeBytes { j in
                pointers.withUnsafeMutableBufferPointer { c in
                    container(instance, j.bindMemory(to: UInt8.self).baseAddress, UInt32(json.count), UnsafePointer(c.baseAddress), UInt32(c.count))
                }
            }
        }
        let owned = made.map { Unmanaged<AnyObject>.fromOpaque($0).takeRetainedValue() }
        session?.log("hatch tabContainer: \(owned.map { "the app's \(type(of: $0))" } ?? "Exact's")")
        return owned
    }

    /// `element` (built, changed), `elementEnded` or, before a frame's web
    /// view or video's item is made, `elementConfiguration` (LLP
    /// 1075.003.000, LLP 1020.002 §9): its view, its kind's platform object
    /// (a `WKWebViewConfiguration` or video's `NSMutableDictionary` at `configuring`), and
    /// `{"hatch", "node", "id", "kind", "data"}`. `quiet` leaves the call out
    /// of the journal (a list row's after the first; `state` counts them).
    /// True when the hatch set `reusable` (LLP 1075.003.000.000 §8).
    /// A node's plan site, by which its hatch's calls are timed (§3.1): asked
    /// of the runner once a node, and only where calls are timed at all. A
    /// node's last call finds what its first kept, the runner's node being
    /// gone by then.
    private func planSite(_ id: UInt32, ended: Bool) -> Int? {
        guard HatchDiagnosticsLink.measuring, let session else { return nil }
        if ended { return hatchSites.removeValue(forKey: id) ?? nil }
        if let known = hatchSites[id] { return known }
        let reply = try? JSONSerialization.jsonObject(with: Data(session.runtime.ask(exact_node, "{\"id\":\(id)}").utf8)) as? [String: Any]
        let site = (reply?["site"] as? NSNumber)?.intValue
        hatchSites[id] = .some(site)
        return site
    }

    @discardableResult
    func elementHatch(_ node: NodeView, event: UInt32, platform: AnyObject?, quiet: Bool = false) -> Bool {
        guard hatchesConnected, let instance, let call = elementCall else { return false }
        let fields: [String: Any] = ["hatch": node.props["hatch"] ?? "", "node": node.id, "id": node.props["id"] ?? "", "kind": node.kind]
        var json = (try? JSONSerialization.data(withJSONObject: fields)) ?? Data("{}".utf8)
        json.removeLast()
        json.append(Data(",\"data\":\(node.props["dataset"] ?? "{}")}".utf8))
        let word = node.props["hatch"] ?? ""
        let moment = RouteHatchEvent(rawValue: event)?.name ?? "changed"
        if !quiet { session?.log("hatch element \(word) #\(node.id): \(moment)") }
        // ElementHatches counts a node's calls; the store times them.
        let flags = timedHatch("element \(word)", moment, site: planSite(node.id, ended: event == 2), counts: false) {
            json.withUnsafeBytes { j in
                call(instance, event, Unmanaged.passUnretained(node).toOpaque(), platform.map { Unmanaged.passUnretained($0).toOpaque() },
                     j.bindMemory(to: UInt8.self).baseAddress, UInt32(json.count))
            }
        }
        // A span its hatch left open ends with the node, abandoned.
        if event == 2 { session?.natives.diagnostics?.ended(node: node.id) }
        return flags & 1 != 0
    }

    /// `toolbar` for the window toolbar Exact installed (macOS, LLP
    /// 1075.003.000 §3.7).
    func toolbarHatch(_ toolbar: AnyObject, window: AnyObject) {
        guard hatchesConnected, let instance, let call = toolbarCall else { return }
        session?.log("hatch toolbar: built")
        timedHatch("toolbar", "built") { call(instance, Unmanaged.passUnretained(toolbar).toOpaque(), Unmanaged.passUnretained(window).toOpaque()) }
    }

    /// After the session's module is made: hand it the host's callbacks
    /// when its table has hatches, then let the presenter replay the objects
    /// it built before (a cold launch's, LLP 1075.003 Q3 (c)).
    /// The module's side of the hatch table, given before any hatch is
    /// called: its frame clock and diagnostics work from here.
    func openHatches(_ connect: HatchConnectFn, _ module: UnsafeMutableRawPointer) {
        // A new module is a new incarnation: its counts start at nothing.
        session?.natives.diagnostics?.reset()
        takeBreadcrumb()
        connect(module, hatchHostTable)
    }

    /// Connect only the asset lookup callback when UI hatches are disabled or absent (LLP 1067.001 D4).
    func openAssetOnly(_ connect: HatchConnectFn, _ module: UnsafeMutableRawPointer) {
        connect(module, hatchHostTableOff)
    }

    func connectHatches(_ navigation: HatchNavigationFn, _ route: HatchRouteFn, _ tabs: HatchTabsFn?,
                        _ tabContainer: HatchTabContainerFn?, _ element: HatchElementFn?, _ toolbar: HatchToolbarFn?) {
        hatchCalls = (navigation, route)
        tabsCall = tabs
        tabContainerCall = tabContainer
        elementCall = element
        toolbarCall = toolbar
        hatchesConnected = true
        session?.log("hatch: connected")
        DispatchQueue.main.async { [weak self] in self?.onHatchesConnected?() }
    }

    private var hatchTarget: ((navigation: HatchNavigationFn, route: HatchRouteFn), UnsafeMutableRawPointer)? {
        guard hatchesConnected, let instance, let hatchCalls else { return nil }
        return (hatchCalls, instance)
    }

    /// `navigation` for a controller Exact built (`built`), or the handle's
    /// end (`!built`): returns the stack's `showsBar`, Exact's default when
    /// no hatch ran.
    func navigationHatch(_ controller: AnyObject, built: Bool, showsBar: Bool, label: String) -> Bool {
        guard let (calls, module) = hatchTarget else { return showsBar }
        let hatch = calls.navigation
        let flags = timedHatch("navigation", built ? "built" : "ended") { hatch(module, built ? 0 : 1, Unmanaged.passUnretained(controller).toOpaque(), showsBar ? 1 : 0) }
        guard built else { return showsBar }
        let shows = flags & 1 != 0
        session?.log("hatch navigation \(label): built, showsBar \(shows)\(shows != showsBar ? " (the hatch's)" : "")")
        return shows
    }

    /// `route` (built, changed) or `routeEnded`, with the route's `data-*`
    /// words (its `dataset` row, already a JSON object of strings).
    func routeHatch(_ event: RouteHatchEvent, controller: AnyObject, navigation: AnyObject?, scroll: AnyObject?,
                   key: String, dataset: String?) {
        guard let (calls, module) = hatchTarget else { return }
        let hatch = calls.route
        let keyJSON = (try? JSONSerialization.data(withJSONObject: [key])).map { String(decoding: $0, as: UTF8.self).dropFirst().dropLast() } ?? "\"\""
        let json = Data("{\"key\":\(keyJSON),\"data\":\(dataset ?? "{}")}".utf8)
        let raw = { (o: AnyObject?) in o.map { Unmanaged.passUnretained($0).toOpaque() } }
        session?.log("hatch route \(key): \(event.name)")
        timedHatch("route", event.name) {
            json.withUnsafeBytes { j in
                hatch(module, event.rawValue, raw(controller), raw(navigation), raw(scroll),
                      j.bindMemory(to: UInt8.self).baseAddress, UInt32(json.count))
            }
        }
        if event == .ended { session?.presenter.hatchElements?.regions.ended(scope: "route \(key)") }
    }
}
