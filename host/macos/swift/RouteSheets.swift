import AppKit

/// A sheet starts a new window. A fullscreen route fills its presenting window.
final class AppRouteSheets {
  private(set) var windows: [MacRouteSheet] = []
  var front: NSWindow? { windows.last }
  var toolbar: AnyObject? { windows.last?.toolbarStorage }
  private var pending: [[ExactSceneEntry]]?
  private var ending: MacRouteSheet?
  @MainActor private lazy var inspector = MacInspector()
  private var applying = false
  private var takeAgain = false
  private var retryAfterDrain = false

  @MainActor func retry(_ host: SessionView) { if retryAfterDrain { settle(host) } }

  func retryAttachment() { retryAfterDrain = true }

  private var chromeChanged = false
  func changedChrome() { chromeChanged = true }

  var transitioning: Bool { applying || ending != nil || pending != nil }

  // AppKit can finish presentation before the page receives its first local allocation.
  @MainActor var probePending: Bool {
    transitioning || inspector.measuring || windows.contains { $0.measuring }
  }

  func deferTake() -> Bool {
    if applying { takeAgain = true }
    return applying
  }

  // Return the first group outside the document, if any.
  func prepare(_ groups: [[ExactSceneEntry]]) -> UInt32? {
    pending = []
    var stacks: [[ExactSceneEntry]] = []
    for pages in groups {
      guard let root = pages.first, pages.allSatisfy({ $0.node != 0 }) else { return nil }
      switch ScenePresentation(rawValue: root.presentation) {
      case .sheet, .modaloncompact, .inspector:
        stacks.append(pages)
      case .fullscreen:
        if let index = stacks.indices.last { stacks[index].append(contentsOf: pages) }
      default: return nil
      }
    }
    pending = stacks
    return stacks.first?.first?.modal_group
  }

  // AppKit can move focus while beginning or ending a sheet. Defer a
  // reentrant take until focus is back and the current commands have run.
  @discardableResult
  @MainActor func settle(_ host: SessionView, beforeCommit: Bool = false) -> Bool {
    let changed = pending != nil || retryAfterDrain
    guard !applying, ending == nil, !host.retired,
      changed || chromeChanged || inspector.resized(host),
      let snapshot = host.snapshot, let document = host.window
    else { return false }
    if changed && waitingForDialog(host) { return false }
    let previous = host.routeOwners
    retryAfterDrain = false
    applying = true
    reconcile(host, snapshot, document, changed: changed)
    applying = false
    host.routeRoots.restoreFocus(host)
    guard takeAgain else { return false }
    takeAgain = false
    if beforeCommit, !macCoreOffMain, !transitioning, windows.isEmpty,
      host.routeOwners.needsFirstFit(since: previous, views: host.views)
    {
      return true
    }
    DispatchQueue.main.async { [weak host] in host?.take() }
    return false
  }

  @MainActor private func reconcile(
    _ host: SessionView, _ snapshot: Snapshot, _ document: NSWindow, changed: Bool
  ) {
    if inspector.reconcile(host, snapshot, changed: changed) {
      pending = nil
      if !macCoreOffMain { takeAgain = true }
      return
    }
    if retryAfterDrain { return }
    if let stacks = pending {
      // A released column still has its old width in this snapshot.
      if !stacks.isEmpty {
        if takeAgain { return }
        if macCoreOffMain, let session = host.session,
          host.routeOwners.clearing || !macOwnersReleased(session)
        {
          retryAfterDrain = true
          return
        }
      }
      let keep = windows.elementsEqual(stacks.prefix(windows.count)) { $0.visit == $1.first?.visit }
      if !keep, let sheet = windows.last {
        ending = sheet
        sheet.end(live: true)
        return
      }
      pending = nil
      for (index, entries) in stacks.enumerated() {
        guard let root = entries.first, let node = snapshot.node(root.node) else { break }
        if index == windows.count {
          let parent = front ?? document
          let available = parent.contentView?.frame.size ?? host.frame.size
          var height = MacRouteHeight()
          let initial = height.open(root.route, CGFloat(node.height), parent)
          let size = CGSize(
            width: min(available.width, max(1, CGFloat(node.width))),
            height: min(available.height, max(1, initial)))
          // AppKit constrains resizable sheets to the available screen.
          var style: NSWindow.StyleMask = [.titled]
          if parent.screen != nil && parent.styleMask.contains(.resizable) {
            style.insert(.resizable)
          }
          let sheet = MacRouteSheet(
            contentRect: CGRect(origin: .zero, size: size),
            styleMask: style, backing: .buffered, defer: true)
          let previous = host.pointerRoot
          host.shortcutInput.cancel()
          windows.append(sheet)
          sheet.sizing = height
          sheet.start(host, root, parent)
          host.movePointerTracking(from: previous)
        }
        windows[index].showPages(entries, snapshot)
      }
      host.keyViewLoopDirty = true
    }
    chromeChanged = false
    if !windows.isEmpty { syncRouteToolbars(host, snapshot) }
  }

  @MainActor func ended(_ sheet: MacRouteSheet, _ host: SessionView) {
    guard ending === sheet, windows.last === sheet, !host.retired else { return }
    let previous = host.pointerRoot
    windows.removeLast()
    host.movePointerTracking(from: previous)
    ending = nil
    settle(host)
    if !transitioning, let presenter = sheet.presenter, macInputWindow(host) === presenter,
      let previous = sheet.previous, previous.window === presenter,
      !previous.isHiddenOrHasHiddenAncestor, presenter.firstResponder !== previous
    {
      presenter.makeFirstResponder(previous)
    }
  }

  @MainActor func retire() {
    pending = nil
    inspector.retire()
    let closing = ending
    ending = nil
    while let sheet = windows.popLast() {
      if sheet !== closing { sheet.end(live: false) }
    }
  }
}

final class MacRouteSheet: NSWindow {
  weak var host: SessionView?
  var toolbarStorage: AnyObject?
  fileprivate var sizing = MacRouteHeight()
  private let pane = AppRoutePane()
  private(set) var visit: UInt64 = 0
  private var pages: [ExactContentOwnerId] = []
  private var observation: NSKeyValueObservation?
  private var appearanceObservation: NSKeyValueObservation?
  fileprivate var measuring = false
  private(set) weak var presenter: NSWindow?
  fileprivate(set) weak var previous: NSView?
  var route: UInt32? { pages.last?.node }
  private(set) var pushed = false

  func start(_ host: SessionView, _ root: ExactSceneEntry, _ parent: NSWindow) {
    self.host = host
    visit = root.visit
    presenter = parent
    previous = parent.firstResponder as? NSView
    isReleasedWhenClosed = false
    // A new sheet otherwise inherits from the app, even with a window override.
    appearanceObservation = parent.observe(\.appearance, options: [.initial, .new]) {
      [weak self] presenter, _ in
      self?.appearance = presenter.appearance
    }
    autorecalculatesKeyViewLoop = false
    contentView = pane
    observation = pane.observe(\.safeAreaInsets) { view, _ in view.needsLayout = true }
    pane.onLayout = { [weak self] in self?.measure() }
    parent.beginSheet(self) { [weak host, weak self] _ in
      guard let self, let host else { return }
      DispatchQueue.main.async { [weak self, weak host] in
        if let self, let host { host.routeSheets.ended(self, host) }
      }
    }
  }

  func showPages(_ entries: [ExactSceneEntry], _ snapshot: Snapshot) {
    guard let host else { return }
    let next = entries.compactMap { entry in
      snapshot.node(entry.node).map {
        ExactContentOwnerId(node: entry.node, generation: $0.generation)
      }
    }
    if let top = pages.last, next.last?.node != top.node || next.last?.generation != top.generation
    {
      host.routeOwners.stopMeasuring(top)
    }
    let common = min(pages.count, next.count)
    let firstChange =
      (0..<common).first {
        pages[$0].node != next[$0].node || pages[$0].generation != next[$0].generation
      } ?? common
    if firstChange < pages.count {
      let retained = Dictionary(
        uniqueKeysWithValues: next.dropFirst(firstChange).lazy.map { ($0.node, $0.generation) })
      for id in pages.dropFirst(firstChange) where retained[id.node] != id.generation {
        releasePage(host, id)
      }
    }
    // A fullscreen root shares the pane but starts a new Back history.
    pushed =
      entries.count > 1 && entries[entries.count - 2].modal_group == entries.last?.modal_group
    pages = next
    for id in pages
    where host.views[id.node]?.superview !== pane
      || host.routeOwners.pane(id.node, id.generation) !== pane
    {
      _ = host.attachRoute(id, to: pane)
    }
    measure()
  }

  // AppKit may lay out several times during a scene update. Sample after acknowledgement.
  fileprivate func measure() {
    guard !measuring else { return }
    measuring = true
    DispatchQueue.main.async { [weak self] in
      guard let self else { return }
      self.measuring = false
      guard let host = self.host, !host.retired, let id = self.pages.last,
        host.routeOwners.pane(id.node, id.generation) === self.pane
      else { return }
      if self.pages.count == 1 { self.sizing.fit(self, self.pane, id) }
      host.reportRoute(id, content: self.pane)
    }
  }

  private func releasePage(_ host: SessionView, _ id: ExactContentOwnerId) {
    if host.detachRoute(id, from: pane) { host.reportRoute(id, content: nil) }
  }

  func end(live: Bool) {
    host?.shortcutInput.cancel()
    if let host, host.pointerRoot === pane { host.pointerInput.cancel() }
    sizing = MacRouteHeight()
    appearanceObservation = nil
    observation = nil
    pane.onLayout = nil
    if let host, live {
      for id in pages { releasePage(host, id) }
    }
    pages.removeAll()
    toolbarStorage = nil
    host = nil
    presenter?.endSheet(self)
    if !live { orderOut(nil) }
  }

  private var inputHost: SessionView? {
    guard let host, !host.routeSheets.transitioning, macInputWindow(host) === self else {
      return nil
    }
    return host
  }

  override func resignKey() {
    if let host, host.routeSheets.front === self { host.shortcutInput.cancel() }
    super.resignKey()
    guard let host = inputHost else { return }
    host.pointerInput.end(host)
    host.leavePointer()
  }

  override func sendEvent(_ event: NSEvent) {
    if let host = inputHost, let session = host.session {
      if host.shortcutInput.hold(event, session) { return }
      if host.pointerInput.route(host, event, from: self) { return }
      if routeAppEditorKey(host, self, event) { return }
      if handleContentTab(event, host, from: pane) { return }
    }
    super.sendEvent(event)
  }

  // The document's SessionView is outside the sheet's responder chain.
  override func keyDown(with event: NSEvent) {
    guard let host = inputHost, event.window == nil || event.window === self else { return }
    if event.keyCode == 53 && appOpenDialogsCount(host) == 0 {
      cancelOperation(nil)
      return
    }
    if !host.dispatchMacKeyEvent(event) { super.keyDown(with: event) }
  }

  override func makeFirstResponder(_ responder: NSResponder?) -> Bool {
    !macVideoBlocksFocus(responder) && super.makeFirstResponder(responder)
  }

  override func selectKeyView(following view: NSView) {
    guard let host = inputHost else { return }
    if !host.traverseContent(from: view, forward: true) { super.selectKeyView(following: view) }
    revealMacKeyView(host, from: view)
  }

  override func selectKeyView(preceding view: NSView) {
    guard let host = inputHost else { return }
    if !host.traverseContent(from: view, forward: false) { super.selectKeyView(preceding: view) }
    revealMacKeyView(host, from: view)
  }

  override func selectNextKeyView(_ sender: Any?) {
    guard let host = inputHost else { return }
    if firstResponder === self { return selectKeyView(following: pane) }
    host.rebuildKeyViewLoopIfNeeded()
    super.selectNextKeyView(sender)
  }

  override func selectPreviousKeyView(_ sender: Any?) {
    guard let host = inputHost else { return }
    if firstResponder === self { return selectKeyView(preceding: pane) }
    host.rebuildKeyViewLoopIfNeeded()
    super.selectPreviousKeyView(sender)
  }

  override func cancelOperation(_ sender: Any?) { _ = inputHost?.performNavigationBack() }

  override func performKeyEquivalent(with event: NSEvent) -> Bool {
    if event.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command,
      let host = inputHost, let key = event.charactersIgnoringModifiers
    {
      if key == "." {
        cancelOperation(nil)
        return true
      }
      if key == "[", appMenuAllowsBack(host) { return host.performNavigationBack() }
    }
    return super.performKeyEquivalent(with: event)
  }
}
