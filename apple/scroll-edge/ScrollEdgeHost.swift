import ObjectiveC
import UIKit

/// Keep outgoing edges through an interactive pop. Reset authored overrides
/// when the row retires or the host reuses a view (LLP 1172.002 E7).
@MainActor
final class ScrollEdgeHost {
  private struct Applied: Equatable {
    let scroll: ObjectIdentifier
    let rtl: Bool
    let effect, soft, hard, hidden: UInt32

    @MainActor init(_ view: UIScrollView, _ row: ExactSceneScrollEdge = .init()) {
      scroll = ObjectIdentifier(view)
      rtl = view.effectiveUserInterfaceLayoutDirection == .rightToLeft
      effect = row.effect
      soft = row.soft
      hard = row.hard
      hidden = row.hidden
    }
    @MainActor func apply(to scroll: UIScrollView) {
      guard #available(iOS 26.0, *) else { return }
      func set(_ edge: UIScrollEdgeEffect, _ physical: UInt32, _ logical: UInt32 = 0) {
        // A direction-relative style takes precedence over the physical side.
        let bit = (soft | hard) & logical == 0 ? physical : logical
        let style: UIScrollEdgeEffect.Style =
          hard & bit != 0 || effect == 2
          ? .hard : (soft & bit != 0 || effect == 1 ? .soft : .automatic)
        let hide = effect == 3 || hidden & (physical | logical) != 0
        if edge.style != style { edge.style = style }
        if edge.isHidden != hide { edge.isHidden = hide }
      }
      set(scroll.topEdgeEffect, 1)
      set(scroll.rightEdgeEffect, 2, rtl ? 16 : 32)
      set(scroll.bottomEdgeEffect, 4)
      set(scroll.leftEdgeEffect, 8, rtl ? 32 : 16)
    }
  }
  private var active: [UInt32: Applied] = [:]
  private var softDefault: Bool = false
  private static let token = NSObject()
  private static let key = UnsafeRawPointer(Unmanaged.passUnretained(token).toOpaque())

  static func attached(to view: SessionView) -> ScrollEdgeHost? {
    objc_getAssociatedObject(view, key) as? ScrollEdgeHost
  }
  static func ensure(on view: SessionView) -> ScrollEdgeHost {
    if let existing = attached(to: view) { return existing }
    let host = ScrollEdgeHost()
    objc_setAssociatedObject(view, key, host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }
  /// Call before opening a session to use UIKit's soft effect on its automatic edges.
  static func useSoftDefaults(on view: SessionView) {
    if #available(iOS 26, *) { ensure(on: view).softDefault = true }
  }

  static func detach(from view: SessionView) {
    guard let host = attached(to: view) else { return }
    for id in host.active.keys { host.resetEffects(on: view.views[id]) }
    host.active.removeAll()
    objc_setAssociatedObject(view, key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
  private func resetEffects(on view: UIView?) {
    guard let scroll = view as? UIScrollView, softDefault || !(scroll is UITextView) else { return }
    Applied(scroll).apply(to: scroll)
  }
  func isTracking(_ id: UInt32) -> Bool { active[id] != nil }

  static func sync(_ id: UInt32, on session: SessionView) {
    guard let scroll = session.views[id] as? UIScrollView else {
      attached(to: session)?.retire(id, nil, keepingDisplay: true)
      return
    }
    let row: ExactSceneScrollEdge? =
      scroll is UITextView ? nil : session.snapshot?.row(id, .scrolledge)
    guard let host = row == nil ? attached(to: session) : ensure(on: session) else { return }
    guard row != nil || host.softDefault else {
      host.retire(id, scroll, keepingDisplay: false)
      return
    }
    var style = row ?? ExactSceneScrollEdge()
    if host.softDefault && style.effect == 0 { style.effect = 1 }
    let next = Applied(scroll, style)
    if host.active[id] == next { return }
    host.active[id] = next
    next.apply(to: scroll)
  }
  func retire(_ id: UInt32, _ view: UIView?, keepingDisplay: Bool) {
    guard !active.isEmpty, active.removeValue(forKey: id) != nil else { return }
    if !keepingDisplay { resetEffects(on: view) }
  }
  func resetRecycled(_ id: UInt32, _ view: UIView) {
    active.removeValue(forKey: id)
    resetEffects(on: view)
  }
}
