// A drag from another app (Finder, Photos, a browser, another Exact app)
// or from this app over a window, carrying files, promised files, plain text,
// a link or custom `x-exact/*` data as `dev.exact.type.<name>` (LLP 1094.001,
// LLP 1094.002 D1–D5): DOM's `dragenter`, `dragover` and `dragleave` at each
// node that hears them in the chain `dropAccept` filters, and `drop` at the
// drop owner when its verdict is copy.
//
// A node hears `dragenter` when the drag comes over its box from outside
// it, and `dragleave` when it leaves the box, is cancelled or leaves the
// window: moves between its own descendants are neither, which is what a
// web handler gets by ignoring an event whose `relatedTarget` it contains,
// as a drop overlay does. A drop a node takes sends that node no
// `dragleave`, as a browser's does, and every other node it entered its
// `dragleave` at once (LLP 1094.002 D3); a drop no node takes, one a field
// takes, and one that carried nothing that arrived is a leave at each node
// entered when it dropped. A disabled control or an inert node hears no
// `dragenter` or `dragover`, but a node that took a drop and was disabled
// before its promised files arrived still hears the `dragleave` the failed
// drop owes it.
//
// AppKit hands a drag to the deepest view under it that registered for its
// types, and a text field or text area registers for text, links and file
// URLs, inserting them. A drag over a field whose own node declares `drop`
// goes to that node. Over any other field it goes to the drop owner above
// when that owner's `dropAccept` takes the drag's files or `x-exact/*` data,
// or, with `dropAccept` omitted, when the drag carries files (LLP 1094.002
// D2); otherwise the field inserts it.
#if os(macOS)
import AppKit
import UniformTypeIdentifiers

/// A projected native container (such as the macOS sidebar's source list) whose
/// rows stand for authored `NodeView`s hidden from view hit-testing (LLP 1094.002 D5).
package protocol SidebarDragTarget: NSView {
    func dragNode(atWindowPoint point: NSPoint) -> NodeView?
}

package enum FileDrag {
    package static let events: Set<String> = ["drop", "dragenter", "dragover", "dragleave"]

    /// What every Exact drag destination registers for: file URLs, promised
    /// files (Photos', Exact's own), plain text and links.
    static let baseTypes: [NSPasteboard.PasteboardType] = [.fileURL, .URL, .string] + NSFilePromiseReceiver.readableDraggedTypes.map { .init($0) }
    /// `baseTypes` by the name the tests use
    static let types: [NSPasteboard.PasteboardType] = baseTypes

    /// A node as it shows one item: its view, and how often a list renewed
    /// it for another (LLP 1078), as a drop that waits keeps it.
    struct Shown: Hashable {
        let view: ObjectIdentifier, renewals: Int
        init(_ node: NodeView) { view = ObjectIdentifier(node); renewals = node.renewals }
    }

    struct LeaveRecord {
        let node: NodeView
        let line: String
        let renewals: Int
        let typesJSON: String
        let enter: DragEnterDelivery?
    }

    /// What a drag offers, read from the callback's `NSDraggingInfo` (LLP 1094.002 D1, D4)
    struct Offer {
        var items: [DragAccept.OfferItem] = []
        var types: [String] = []
        var typesJSON: String = "[]"
        var carries = false, hasFiles = false, copy = false, localProvenance = false
        weak var own: OwnDrag?

        init(items: [DragAccept.OfferItem] = [], carries: Bool = false, hasFiles: Bool = false,
             copy: Bool = false, localProvenance: Bool = false, own: OwnDrag? = nil) {
            self.items = items
            self.types = DragAccept.offerTypes(items)
            self.typesJSON = DragAccept.typesJSON(self.types)
            (self.carries, self.hasFiles, self.copy, self.localProvenance, self.own) = (carries, hasFiles, copy, localProvenance, own)
        }

        func accepts(rule: DragAccept.DropAcceptRule, reject: [String]) -> Bool {
            if rule == .omitted {
                return items.isEmpty ? carries : DragAccept.offerAccepts(items, rule: .omitted, reject: reject, localProvenance: localProvenance)
            }
            return DragAccept.offerAccepts(items, rule: rule, reject: reject, localProvenance: localProvenance)
        }

        func matchesFilesOrCustom(rule: DragAccept.DropAcceptRule, reject: [String]) -> Bool {
            guard case .tokens(let tokens) = rule else { return false }
            let filtered = tokens.filter { $0.isFilePredicate || $0.isCustom }
            guard !filtered.isEmpty else { return false }
            return DragAccept.offerAccepts(items, rule: .tokens(filtered), reject: reject, localProvenance: localProvenance)
        }
    }

    /// The nodes the drag is over that hear `dragenter`, `dragover` or `dragleave`,
    /// innermost first, and the drag's last window point.
    nonisolated(unsafe) private static var entered: [NodeView] = []
    /// The `types` JSON of each entered node's visit, so that its `dragleave` carries them (LLP 1094.002 D7)
    nonisolated(unsafe) private static var visitTypes: [ObjectIdentifier: String] = [:]
    nonisolated(unsafe) private static var sentEnters: [ObjectIdentifier: DragEnterDelivery] = [:]
    nonisolated(unsafe) private static var last = NSPoint.zero
    /// The window `last` is measured in
    nonisolated(unsafe) private static weak var lastWindow: NSWindow?
    /// Bumped by every callback: a pending exit's clear is stale once it moves
    nonisolated(unsafe) private static var turn = 0
    /// The nodes that took a drop still waiting for promised files, each to its count of such drops; a
    /// newer drag's `dragenter` there waits in `held` until they land (LLP 1094.002 D3)
    nonisolated(unsafe) private static var waiting: [Shown: Int] = [:]
    nonisolated(unsafe) private static var held: Set<ObjectIdentifier> = []
    /// The drag and field of the last field drop Exact performed successfully (`performOnField`)
    nonisolated(unsafe) private static var performedOnField: (sequence: Int, field: ObjectIdentifier)?
    /// The tracked drag when a node of the app began it (LLP 1094.000 D16): its source's `dragstart` goes before the
    /// tracker's first event of it, and its `dragend` after the leaves the tracker owes it, a deferred exit's among them
    nonisolated(unsafe) private static var own: OwnDrag?
    private static let side = NSObject()
    /// What each node in the chain last heard of the drag on this visit, its `dragover` line, and the frame that looks
    /// again (LLP 1094.000 D18)
    nonisolated(unsafe) private static var heard: [ObjectIdentifier: String] = [:]
    nonisolated(unsafe) private static var lookLink: CADisplayLink?
    nonisolated(unsafe) private static weak var lookWindow: NSWindow?
    private static let lookTarget = PumpTarget()
    /// The offer the look answers from, saved from the platform's last report, as `NSDraggingInfo` lives only in its callback
    nonisolated(unsafe) private static var offer: Offer?
    /// The modifiers held at the platform's last report, which the look's records carry (LLP 1094.000 D18)
    nonisolated(unsafe) private static var flags: NSEvent.ModifierFlags = []
    /// The drag followed, by its `draggingSequenceNumber`, and the view that last reported it: an exit or an end of
    /// another drag, or an exit from a view the drag moved on from, lets nothing go
    nonisolated(unsafe) private static var sequence: Int?
    nonisolated(unsafe) private static weak var reporter: NSView?
    /// The presenter the drag was last reported over, whose view leaving its window ends it (`left`), over a gap in it too
    nonisolated(unsafe) private static weak var owner: Presenter?
    /// The presenters with a node that hears `dragover` or declares `dropAccept`, `dropReject` or `springload`, for which a frame looks again at a drag held still
    nonisolated(unsafe) static let hovering = NSHashTable<Presenter>(options: [.weakMemory, .objectPointerPersonality])
    /// The paths, text, link and custom items of the agent's drag held over the window, which a `dragenter` of the same
    /// moves (LLP 1094.000 D18)
    nonisolated(unsafe) static var agentPayload: [[UInt8]]?
    /// Whether each destination set `numberOfValidItemsForDrop` to a subset, so that the full count comes back when every item matches again (LLP 1094.002 D4)
    nonisolated(unsafe) private static var subsetApplied: [ObjectIdentifier: Bool] = [:]
    /// Each dragged item's own `imageComponentsProvider`, by sequence and index, restored with the full count
    nonisolated(unsafe) private static var savedDragImages: [Int: [Int: () -> [NSDraggingImageComponent]]] = [:]
    /// The `DropClipView` around a native editor and its clock, for edge scrolling while Exact claims the drag there (LLP 1094.000 D15)
    nonisolated(unsafe) private static weak var edgeScrollClip: DropClipView?
    nonisolated(unsafe) private static var edgeScrollClock: CFTimeInterval?

    // MARK: Provenance and the offer (LLP 1094.002 D1, D2, D4)

    static func ownDrag(for info: NSDraggingInfo) -> OwnDrag? {
        OwnDrag.active(sequence: info.draggingSequenceNumber) ?? (info.draggingSource as? OwnDragSource)?.own
    }

    private static func concreteMimes(for url: URL, contentType: UTType?) -> [String] {
        var out: [String] = []
        if let ut = contentType {
            for mime in mimes(for: ut) where !out.contains(where: { DragAccept.utf8Equal($0, mime) }) { out.append(mime) }
        }
        let ext = url.pathExtension
        if !ext.isEmpty, let ut = UTType(filenameExtension: ext) {
            for mime in mimes(for: ut) where !out.contains(where: { DragAccept.utf8Equal($0, mime) }) { out.append(mime) }
        }
        return out
    }

    static func mimes(for ut: UTType) -> [String] {
        if let preferred = ut.preferredMIMEType {
            let lower = DragAccept.lowerAscii(preferred)
            if !lower.isEmpty { return [lower] }
        }
        if let first = ut.tags[.mimeType]?.first {
            let lower = DragAccept.lowerAscii(first)
            if !lower.isEmpty { return [lower] }
        }
        return []
    }

    /// What a dragged file URL is on disk, read once for every `dropAccept` file predicate: a regular
    /// file, a link's target included (with its MIME types and name), a document package (with its
    /// content-type MIME and no name for an ending to match), or none for a plain folder, a special file,
    /// a dangling link or a missing file, whatever their names say (LLP 1094.002 D2, D4).
    struct ResolvedFile {
        let url: URL
        let mimes: [String]
        let name: String?
    }

    static func resolveFile(of url: URL) -> ResolvedFile? {
        guard url.isFileURL else { return nil }
        let keys: Set<URLResourceKey> = [.isSymbolicLinkKey, .isRegularFileKey, .isPackageKey, .contentTypeKey]
        var target = url
        target.removeAllCachedResourceValues()
        guard var values = try? target.resourceValues(forKeys: keys) else { return nil }
        if values.isSymbolicLink == true {
            target = target.resolvingSymlinksInPath()
            target.removeAllCachedResourceValues()
            guard let resolved = try? target.resourceValues(forKeys: keys), resolved.isSymbolicLink != true else { return nil }
            values = resolved
        }
        if values.isRegularFile == true {
            return ResolvedFile(url: target, mimes: concreteMimes(for: target, contentType: values.contentType), name: target.lastPathComponent)
        }
        if values.isPackage == true {
            return ResolvedFile(url: target, mimes: values.contentType.map(mimes(for:)) ?? [], name: nil)
        }
        return nil
    }

    /// An item's files, read through public AppKit API, its promise before its file URL;
    /// `inspectOffer`, `receive` and the agent's drag share them (LLP 1094.002 D4).
    struct PhysicalItemFiles {
        let promise: NSFilePromiseReceiver?
        /// The promise's MIME types, by its `fileTypes`
        let promiseMimes: [String]
        let url: URL?
        /// The MIME types and name of the regular file or document package `url` resolves to;
        /// a package carries only its content-type MIME and no name for an ending to match
        private let urlMimes: [String]
        private let regularName: String?

        init(promise: NSFilePromiseReceiver? = nil, url: URL? = nil) {
            var promiseMimes: [String] = []
            for ut in (promise?.fileTypes ?? []).compactMap({ UTType($0) }) {
                for m in FileDrag.mimes(for: ut) where !promiseMimes.contains(where: { DragAccept.utf8Equal($0, m) }) {
                    promiseMimes.append(m)
                }
            }
            (self.promise, self.promiseMimes, self.url) = (promise, promiseMimes, url)
            let resolved = url.flatMap(FileDrag.resolveFile)
            urlMimes = resolved?.mimes ?? []
            regularName = resolved?.name
        }

        /// The name the item's file arrives under, where it is known as the drag moves: a promise names its
        /// files only as they arrive (`receive`), whatever file URL the item also carries
        var knownName: String? { promise == nil ? regularName : nil }

        /// The item's file MIME types, its promise's and then its file URL's, each once
        var fileMimes: [String] {
            var out: [String] = []
            for m in promiseMimes + urlMimes where !out.contains(where: { DragAccept.utf8Equal($0, m) }) {
                out.append(m)
            }
            return out
        }
    }

    private static func collectPhysicalFiles(_ info: NSDraggingInfo) -> (byIndex: [Int: PhysicalItemFiles], fallback: [(Int, PhysicalItemFiles)]) {
        let board = info.draggingPasteboard
        let pbItems = board.pasteboardItems ?? []
        if !pbItems.isEmpty {
            // Ask for `NSFilePromiseReceiver` and then `NSPasteboardItem`, so that AppKit reports every
            // item at its own index: an item with no readable promise comes as an `NSPasteboardItem` and
            // never takes a later item's receiver (LLP 1094.002 D4).
            var promisesByIndex: [Int: NSFilePromiseReceiver] = [:]
            info.enumerateDraggingItems(
                options: [],
                for: nil,
                classes: [NSFilePromiseReceiver.self, NSPasteboardItem.self],
                searchOptions: [:]
            ) { item, index, _ in
                if let promise = item.item as? NSFilePromiseReceiver {
                    promisesByIndex[index] = promise
                }
            }
            var byIndex: [Int: PhysicalItemFiles] = [:]
            for (index, item) in pbItems.enumerated() {
                let url = item.string(forType: .fileURL).flatMap { URL(string: $0) }.flatMap { $0.isFileURL ? $0 : nil }
                if promisesByIndex[index] != nil || url != nil {
                    byIndex[index] = PhysicalItemFiles(promise: promisesByIndex[index], url: url)
                }
            }
            return (byIndex, [])
        }
        var fallback: [(Int, PhysicalItemFiles)] = []
        info.enumerateDraggingItems(
            options: [],
            for: nil,
            classes: [NSFilePromiseReceiver.self, NSURL.self],
            searchOptions: [.urlReadingFileURLsOnly: true]
        ) { item, index, _ in
            if let promise = item.item as? NSFilePromiseReceiver {
                fallback.append((index, PhysicalItemFiles(promise: promise)))
            } else if let url = item.item as? URL, url.isFileURL {
                fallback.append((index, PhysicalItemFiles(url: url)))
            }
        }
        return ([:], fallback)
    }

    /// Whether `item`'s plain text and link count, at hover and release alike: for an item with no file
    /// or an Exact node's file item (`NodeItem.type`), but not for another app's file item (LLP 1094.002 D4)
    private static func itemExposesWords(_ item: NSPasteboardItem, hasFile: Bool) -> Bool {
        !hasFile || item.types.contains(.init(NodeItem.type))
    }

    /// What `info` offers, read without loading another app's custom data during the hover (LLP 1094.002 D2)
    static func inspectOffer(_ info: NSDraggingInfo) -> Offer {
        let board = info.draggingPasteboard
        let own = ownDrag(for: info)
        let copy = info.draggingSourceOperationMask.contains(.copy)
        let (physicalFiles, fallbackFiles) = collectPhysicalFiles(info)
        let pbItems = board.pasteboardItems ?? []
        var items: [DragAccept.OfferItem] = []
        items.reserveCapacity(pbItems.count)

        for (index, item) in pbItems.enumerated() {
            let pf = physicalFiles[index]
            let hasFile = pf != nil
            // Every file form of the item (LLP 1094.002 D4)
            let fileMimes = pf?.fileMimes ?? []
            let unknownFileType = pf?.promise != nil && pf?.promiseMimes.isEmpty == true
            var hasText = false
            var hasUrl = false
            if itemExposesWords(item, hasFile: hasFile) {
                if item.types.contains(.string), let s = item.string(forType: .string), !s.isEmpty {
                    hasText = true
                }
                if item.types.contains(.URL), let uStr = item.string(forType: .URL), let u = URL(string: uStr), !u.isFileURL {
                    hasUrl = true
                }
            }
            // Custom types only at indices in `0..<256` (LLP 1094.002 D1, D4)
            var customTypes: [String] = []
            var localData: (type: String, data: String)?
            if index < DragAccept.maxDropCustomItems {
                for pbType in item.types {
                    if let exact = DragAccept.fromAppleCustomType(pbType.rawValue) {
                        if !customTypes.contains(where: { DragAccept.utf8Equal($0, exact) }) { customTypes.append(exact) }
                    }
                }
                if let own, own.items.indices.contains(index),
                   let ty = own.items[index].customType, let data = own.items[index].customData {
                    localData = (ty, data)
                }
            }
            items.append(DragAccept.OfferItem(
                hasText: hasText,
                hasUrl: hasUrl,
                hasFile: hasFile,
                fileMimes: fileMimes,
                unknownFileType: unknownFileType,
                provisionalUriList: false,
                provisionalTextLink: false,
                fileName: pf?.knownName,
                unknownFileName: pf?.promise != nil,
                customTypes: customTypes,
                localCustomData: localData
            ))
        }

        // Read the enumerated files of a test pasteboard that has no `pasteboardItems`
        if items.isEmpty && !fallbackFiles.isEmpty {
            for (_, pf) in fallbackFiles.sorted(by: { $0.0 < $1.0 }) {
                items.append(DragAccept.OfferItem(hasFile: true, fileMimes: pf.fileMimes, unknownFileType: pf.promise != nil && pf.promiseMimes.isEmpty,
                                                  fileName: pf.knownName, unknownFileName: pf.promise != nil))
            }
        }
        let hasFiles = items.contains { $0.hasFile } || carriesFiles(info)
        let carries = items.contains { $0.hasFile || $0.hasText || $0.hasUrl || !$0.customTypes.isEmpty }
            || board.availableType(from: baseTypes) != nil
        return Offer(items: items, carries: carries, hasFiles: hasFiles, copy: copy, localProvenance: own != nil, own: own)
    }

    /// Whether the drag carries anything Exact tracks: a base type, or a valid `dev.exact.type.*` in one of its first 256 items
    static func carries(_ info: NSDraggingInfo) -> Bool {
        if info.draggingPasteboard.availableType(from: baseTypes) != nil { return true }
        let pbItems = info.draggingPasteboard.pasteboardItems ?? []
        for item in pbItems.prefix(DragAccept.maxDropCustomItems) {
            if item.types.contains(where: { DragAccept.fromAppleCustomType($0.rawValue) != nil }) { return true }
        }
        return false
    }

    /// Whether the drag carries files, as file URLs or promised files.
    static func carriesFiles(_ info: NSDraggingInfo) -> Bool {
        let board = info.draggingPasteboard
        return board.canReadObject(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
            || board.canReadObject(forClasses: [NSFilePromiseReceiver.self], options: nil)
    }

    // MARK: Resolution, verdicts and fields (LLP 1094.002 D2, D3)

    private struct Resolved {
        let verdict: DragAccept.Verdict
        let target: NodeView?
        let winner: NodeView?
        let chain: [NodeView]
        let presenter: Presenter?
        let fieldOwnedByExact: Bool
        let fieldKeepsNative: Bool
        let rule: DragAccept.DropAcceptRule
        let reject: [String]
    }

    /// The native editor `view` is or edits. One that is not editable inserts no drag (`NSText.isEditable`,
    /// `NSTextField.isEditable`), so a drag treats it as any other view.
    static func fieldView(for view: NSView) -> NSView? {
        if let editor = view as? FieldEditor {
            guard editor.isEditable, let field = editor.delegate as? NSView, (field as? NSTextField)?.isEditable != false else { return nil }
            return field
        }
        if let area = view as? TextArea { return area.isEditable ? area : nil }
        if let field = view as? Field { return field.isEditable ? field : nil }
        return nil
    }

    /// Whether a native field (`FieldEditor`, `Field`, `TextArea`) inserts `info`
    /// itself, for `SpringLoadMac` and the fields' forwarding
    static func fieldKeepsNative(_ view: NSView, _ info: NSDraggingInfo) -> Bool {
        guard fieldView(for: view) != nil else { return false }
        let liveOffer = inspectOffer(info)
        return resolve(view, at: info.draggingLocation, in: view.window, offer: liveOffer).fieldKeepsNative
    }

    /// Whether `node`'s verdict on `info` is copy, for `SpringLoadMac`
    static func accepts(_ node: NodeView, _ info: NSDraggingInfo) -> Bool {
        guard let presenter = node.presenter, presenter.views[node.id] === node,
              node.handlers.contains("drop"), !node.inert, !node.disabled else { return false }
        let liveOffer = inspectOffer(info)
        let (rule, reject, _) = DragAccept.rule(of: node.props)
        let ok = liveOffer.accepts(rule: rule, reject: reject)
        let selfHover = liveOffer.own?.containsSource(
            presenterId: ObjectIdentifier(presenter),
            nodeId: node.id,
            incarnation: node.incarnation
        ) == true
        return DragAccept.computeVerdict(
            hasDrop: true,
            sourceAllowsCopy: liveOffer.copy,
            fieldKeepsNative: false,
            isOwnSourceSelfHover: selfHover,
            accepts: ok
        ) == .copy
    }

    private static func resolve(_ view: NSView, at point: NSPoint, in window: NSWindow?, offer: Offer) -> Resolved {
        let targetView = over(view, at: point)
        let target = targetView.flatMap(NodeView.dropTarget)
        let (allListeners, underPresenter) = under(point, in: window)
        let field = targetView.flatMap(fieldView)
        let fieldOwnsDrop = field != nil && target.map { $0.textArea === field || $0.field === field } == true

        let parsed: (rule: DragAccept.DropAcceptRule, reject: [String], refusals: [String]) =
            target.map { DragAccept.rule(of: $0.props) } ?? (.omitted, [], [])

        let fieldKeepsNative: Bool
        if field != nil && !fieldOwnsDrop {
            if let _ = target {
                switch parsed.rule {
                case .omitted:
                    fieldKeepsNative = !offer.hasFiles
                case .none:
                    fieldKeepsNative = true
                case .tokens:
                    fieldKeepsNative = !offer.matchesFilesOrCustom(rule: parsed.rule, reject: parsed.reject)
                }
            } else {
                // Keep for the field, with no drop target above it, what it can insert: anything but custom data alone
                fieldKeepsNative = !offer.carries || offer.items.contains { $0.hasText || $0.hasUrl || $0.hasFile }
            }
        } else {
            fieldKeepsNative = false
        }

        let verdict: DragAccept.Verdict
        if let target, !fieldKeepsNative, let presenter = target.presenter {
            let ok = offer.accepts(rule: parsed.rule, reject: parsed.reject)
            let selfHover = offer.own?.containsSource(
                presenterId: ObjectIdentifier(presenter),
                nodeId: target.id,
                incarnation: target.incarnation
            ) == true
            verdict = DragAccept.computeVerdict(
                hasDrop: true,
                sourceAllowsCopy: offer.copy,
                fieldKeepsNative: false,
                isOwnSourceSelfHover: selfHover,
                accepts: ok
            )
        } else {
            verdict = .cancel
        }

        let winner: NodeView? = (verdict == .copy) ? target : nil
        // A node that declares `dropAccept` joins the hover chain only as the drop owner with a copy
        // verdict; one without joins it as LLP 1094.000 D18 has it (LLP 1094.002 D3)
        let filteredChain = allListeners.filter { node in
            node.props["dropAccept"] == nil || node === winner
        }
        return Resolved(
            verdict: verdict,
            target: target,
            winner: winner,
            chain: filteredChain,
            presenter: underPresenter ?? target?.presenter,
            fieldOwnedByExact: field != nil && !fieldKeepsNative,
            fieldKeepsNative: fieldKeepsNative,
            rule: parsed.rule,
            reject: parsed.reject
        )
    }

    /// The drop owner over `view` whose verdict is copy
    static func destination(_ view: NSView, _ info: NSDraggingInfo) -> NodeView? {
        let liveOffer = inspectOffer(info)
        guard liveOffer.carries, liveOffer.copy else { return nil }
        return resolve(view, at: info.draggingLocation, in: view.window, offer: liveOffer).winner
    }

    /// The view a drag reported to `view` is over.
    static func over(_ view: NSView, at point: NSPoint) -> NSView? {
        if view is SidebarDragTarget { return hit(at: point, in: view.window) }
        guard view is DropClipView else { return view }
        return hit(at: point, in: view.window) ?? view
    }

    private static func projectedDragView(for view: NSView) -> SidebarDragTarget? {
        var cur: NSView? = view
        while let v = cur {
            if let target = v as? SidebarDragTarget { return target }
            cur = v.superview
        }
        return nil
    }

    /// The view under `point` in `window`, a list's row cell for the row or a
    /// sidebar row's authored tab (LLP 1094.002 D5).
    static func hit(at point: NSPoint, in window: NSWindow?) -> NSView? {
        guard let content = window?.contentView, content.bounds.contains(content.convert(point, from: nil)) else { return nil }
        guard let raw = TableRowCell.whatIsThere({ content.hitTest(content.superview?.convert(point, from: nil) ?? point) }) else { return nil }
        if let projected = projectedDragView(for: raw) {
            return projected.dragNode(atWindowPoint: point)
        }
        return raw
    }

    /// The presenter that owns `view`, found with no `NodeView` cast (`scripts/seam-ratchets.mjs` caps them)
    static func presenterOwning(_ view: NSView) -> Presenter? {
        if let owner, owner.views.values.contains(where: { view === $0 || view.isDescendant(of: $0) }) { return owner }
        for presenter in hovering.allObjects where presenter.views.values.contains(where: { view === $0 || view.isDescendant(of: $0) }) {
            return presenter
        }
        return under(view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil), in: view.window).presenter
    }

    /// `destination` for a drag that does or does not carry files, for the tests and the agent
    static func destination(_ view: NSView, files: Bool) -> NodeView? {
        guard let target = NodeView.dropTarget(view) else { return nil }
        let field = fieldView(for: view)
        guard !files, let field else { return target }
        return target.textArea === field || target.field === field ? target : nil
    }

    static func chain(at point: NSPoint, in window: NSWindow?) -> [NodeView] { under(point, in: window).chain }

    static func under(_ point: NSPoint, in window: NSWindow?) -> (chain: [NodeView], presenter: Presenter?) {
        var view = hit(at: point, in: window)
        var out: [NodeView] = [], presenter: Presenter?
        while let at = view {
            let node = at as? NodeView
            presenter = presenter ?? node?.presenter ?? (at as? DropClipView)?.presenter
            if let node, !node.inert, !node.disabled,
               node.handlers.contains("dragenter") || node.handlers.contains("dragover") || node.handlers.contains("dragleave") {
                out.append(node)
            }
            view = parent(of: at, node: node)
        }
        return (out, presenter)
    }

    static func parent(of view: NSView, node: NodeView?) -> NSView? {
        guard let node, let presenter = node.presenter else { return view.superview }
        let parent = presenter.presentationParent(of: node) ?? presenter.eventParent(of: node)
        if let other = parent?.window, other !== view.window { return view.superview }
        return parent
    }

    // MARK: Chain updates and each visit's `types`

    @discardableResult
    static func update(
        _ next: [NodeView],
        at point: NSPoint,
        in window: NSWindow?,
        records: [ObjectIdentifier: String] = [:],
        renewals: [ObjectIdentifier: Int] = [:],
        leavingTypes: [ObjectIdentifier: String] = [:],
        deferLeaves: Bool = false
    ) -> [LeaveRecord] {
        let next = next.filter { node in renewals[ObjectIdentifier(node)].map { $0 == node.renewals } ?? true }
        let before = entered, previous = (last, lastWindow)
        let currentTypesJSON = offer?.typesJSON ?? "[]"
        entered = next
        (last, lastWindow) = (point, window)
        for node in before where !next.contains(where: { $0 === node }) { heard[ObjectIdentifier(node)] = nil }
        for node in next where !before.contains(where: { $0 === node }) { heard[ObjectIdentifier(node)] = nil }
        let record = { (node: NodeView) in records[ObjectIdentifier(node)] ?? node.dragLine(at(node, point, in: window, previous)) }
        let enters = next.filter { node in node.handlers.contains("dragenter") && !before.contains(where: { $0 === node }) }
            .map { ($0, record($0), Shown($0)) }
        let leaves: [LeaveRecord] = before.filter { node in !next.contains(where: { $0 === node }) }.compactMap { node in
            let key = ObjectIdentifier(node)
            let types = visitTypes.removeValue(forKey: key) ?? currentTypesJSON
            let enter = sentEnters.removeValue(forKey: key)
            guard held.remove(key) == nil, node.handlers.contains("dragleave") else { return nil }
            return LeaveRecord(node: node, line: record(node), renewals: node.renewals, typesJSON: leavingTypes[key] ?? types, enter: enter)
        }
        let enterable = { (node: NodeView, shown: Shown) in
            Shown(node) == shown && node.presenter?.views[node.id] === node
                && !node.inert && !node.disabled && node.handlers.contains("dragenter")
        }
        for (node, line, shown) in enters where Shown(node) == shown {
            visitTypes[ObjectIdentifier(node)] = currentTypesJSON
            if waiting[shown] != nil { held.insert(ObjectIdentifier(node)); continue }
            guard enterable(node, shown) else { entered.removeAll { $0 === node }; visitTypes[ObjectIdentifier(node)] = nil; continue }
            own?.starting()
            guard enterable(node, shown) else { entered.removeAll { $0 === node }; visitTypes[ObjectIdentifier(node)] = nil; continue }
            hearEnter(node, line + "\n" + currentTypesJSON) { enterable($0, shown) }
        }
        for node in entered where !before.contains(where: { $0 === node }) {
            let key = ObjectIdentifier(node)
            if visitTypes[key] == nil { visitTypes[key] = currentTypesJSON }
            if waiting[Shown(node)] != nil && !node.handlers.contains("dragenter") && node.handlers.contains("dragover") {
                held.insert(key)
            }
        }
        if deferLeaves { return leaves }
        for record in leaves {
            own?.starting()
            leave([record])
        }
        return []
    }

    private static func hearEnter(_ node: NodeView, _ line: String, still: @escaping (NodeView) -> Bool) {
        let enter = DragEnterDelivery()
        sentEnters[ObjectIdentifier(node)] = enter
        node.presenter?.dragHoverEvent(node, 55, line, enter: enter, still: still)
    }

    private static func at(_ node: NodeView, _ point: NSPoint, in window: NSWindow?, _ previous: (NSPoint, NSWindow?)) -> NSPoint {
        node.window !== window && node.window === previous.1 ? previous.0 : point
    }

    static func heldEnters(at point: NSPoint, records: [ObjectIdentifier: String] = [:]) {
        for node in entered where held.remove(ObjectIdentifier(node)) != nil { release(node, at: point, record: records[ObjectIdentifier(node)]) }
    }

    private static func release(_ node: NodeView, at point: NSPoint, record: String? = nil) {
        let shown = Shown(node)
        let hovers = { Shown(node) == shown && !node.inert && !node.disabled && node.handlers.contains("dragover") }
        let enterable = { Shown(node) == shown && !node.inert && !node.disabled && node.handlers.contains("dragenter") }
        guard enterable() || hovers() else {
            visitTypes[ObjectIdentifier(node)] = nil
            return entered.removeAll { $0 === node }
        }
        defer { owe() }
        guard enterable() else { return }
        own?.starting()
        guard enterable() else {
            visitTypes[ObjectIdentifier(node)] = nil
            return entered.removeAll { $0 === node }
        }
        let typesJSON = visitTypes[ObjectIdentifier(node)] ?? offer?.typesJSON ?? "[]"
        visitTypes[ObjectIdentifier(node)] = typesJSON
        hearEnter(node, (record ?? node.dragLine(point)) + "\n" + typesJSON) {
            !$0.inert && !$0.disabled && $0.handlers.contains("dragenter")
        }
    }

    static func waits(_ nodes: [Shown]) {
        for node in nodes { waiting[node, default: 0] += 1 }
    }

    static func lands(_ nodes: [Shown]) {
        for key in nodes {
            guard let count = waiting[key] else { continue }
            waiting[key] = count > 1 ? count - 1 : nil
        }
        guard let liveOffer = offer, let window = lastWindow else { return }
        let hitView = hit(at: last, in: window)
        let next = hitView.map { resolve($0, at: last, in: window, offer: liveOffer).chain } ?? []
        let records = Dictionary((next + entered).map { (ObjectIdentifier($0), $0.dragLine(last, held: flags)) }, uniquingKeysWith: { first, _ in first })
        update(next, at: last, in: window, records: records)
        heldLanded(at: last, records: records)
    }

    private static func heldLanded(at point: NSPoint, records: [ObjectIdentifier: String]) {
        for node in entered where waiting[Shown(node)] == nil && held.remove(ObjectIdentifier(node)) != nil {
            release(node, at: point, record: records[ObjectIdentifier(node)])
        }
    }

    // MARK: AppKit's `numberOfValidItemsForDrop`, a subset and back (LLP 1094.002 D4)

    private static func updateValidItemSubset(
        for destinationView: NSView,
        info: NSDraggingInfo,
        resolved: Resolved,
        offer: Offer
    ) {
        let destKey = ObjectIdentifier(destinationView)
        guard resolved.verdict == .copy else {
            // Leave `numberOfValidItemsForDrop` as it is for a refusal or a cancel (LLP 1094.002 D4)
            return
        }
        let total = max(offer.items.count, info.draggingPasteboard.pasteboardItems?.count ?? 0)
        guard total > 0 else { return }
        let validCount = DragAccept.countMatchingItems(
            offer.items,
            rule: resolved.rule,
            reject: resolved.reject,
            localProvenance: offer.localProvenance
        )
        let seq = info.draggingSequenceNumber
        if validCount < total {
            info.numberOfValidItemsForDrop = validCount
            subsetApplied[destKey] = true
            info.enumerateDraggingItems(
                options: [],
                for: destinationView,
                classes: [NSPasteboardItem.self],
                searchOptions: [:]
            ) { item, index, _ in
                if savedDragImages[seq]?[index] == nil, let provider = item.imageComponentsProvider {
                    savedDragImages[seq, default: [:]][index] = provider
                }
                let matches = offer.items.indices.contains(index)
                    && offer.items[index].matches(resolved.rule, reject: resolved.reject, localProvenance: offer.localProvenance)
                if matches {
                    if let saved = savedDragImages[seq]?[index] {
                        item.imageComponentsProvider = saved
                    }
                } else {
                    item.imageComponentsProvider = nil
                }
            }
        } else if subsetApplied[destKey] == true {
            // Restore the full count and the items' own drag images when every item matches again
            info.numberOfValidItemsForDrop = total
            subsetApplied[destKey] = false
            info.enumerateDraggingItems(
                options: [],
                for: destinationView,
                classes: [NSPasteboardItem.self],
                searchOptions: [:]
            ) { item, index, _ in
                if let saved = savedDragImages[seq]?[index] {
                    item.imageComponentsProvider = saved
                }
            }
        }
    }

    // MARK: Destination callbacks (`draggingEntered`, `draggingUpdated`, `draggingExited`, `performDragOperation`)

    /// A destination's `draggingEntered` or `draggingUpdated` at `view`: `.copy` when Exact takes the
    /// drag; `[]` when Exact refuses it over a field it owns, such as one whose own node declares `drop`,
    /// and the field then calls no `super`; `nil` when Exact leaves the drag alone, and a field that keeps
    /// its native editing calls `super`.
    package static func moved(_ view: NSView, _ info: NSDraggingInfo) -> NSDragOperation? {
        let liveOffer = inspectOffer(info)
        let point = info.draggingLocation
        let resolved = resolve(view, at: point, in: view.window, offer: liveOffer)
        // Resolve before the guard on what the drag carries, so that over a field Exact owns nothing goes to `super`:
        // neither a drag of other types, such as RTF, nor an enclosing node's refusal, nor a cancel over the drag's
        // own source (LLP 1094.002 D2, D3)
        guard liveOffer.carries else { return resolved.fieldOwnedByExact ? [] : nil }
        turn &+= 1
        let previous = (last, lastWindow)
        let takeover = agentPayload != nil || sequence.map({ $0 != info.draggingSequenceNumber }) == true
        let records = Dictionary((resolved.chain + (takeover ? [] : entered)).map {
            (ObjectIdentifier($0), $0.dragLine(at($0, point, in: view.window, previous)))
        }, uniquingKeysWith: { first, _ in first })
        let leaving = takeover ? Dictionary(entered.map {
            (ObjectIdentifier($0), $0.dragLine(previous.0, held: flags))
        }, uniquingKeysWith: { first, _ in first }) : [:]
        let leavingTypes = takeover ? visitTypes : [:]
        let renewals = Dictionary(resolved.chain.map { (ObjectIdentifier($0), $0.renewals) }, uniquingKeysWith: { first, _ in first })
        if takeover { ended(records: leaving, leavingTypes: leavingTypes) }
        followOwn(info)
        offer = liveOffer
        flags = NSEvent.modifierFlags
        (sequence, reporter, owner) = (info.draggingSequenceNumber, view, resolved.presenter)
        update(resolved.chain, at: point, in: view.window, records: records, renewals: renewals)
        heldLanded(at: point, records: records)
        owe()
        updateValidItemSubset(for: view, info: info, resolved: resolved, offer: liveOffer)
        followEditorEdgeScroll(over: view, at: point, offer: liveOffer)

        if resolved.verdict == .copy { return .copy }
        // Refuse native editing over a field Exact owns, by its own `drop` or an enclosing node's claim, when Exact does not take the drag
        if resolved.fieldOwnedByExact { return [] }
        return nil
    }

    static func owe() {
        guard offer != nil, let window = lastWindow, let content = window.contentView,
              edgeScrollClip != nil || hovering.allObjects.contains(where: { $0.viewport.window === window }) else { return }
        if lookLink != nil, lookWindow === window, window.isVisible { return }
        lookLink?.invalidate()
        let link = content.displayLink(target: lookTarget, selector: #selector(PumpTarget.tick(_:)))
        lookTarget.fire = { _ in look() }
        link.add(to: .main, forMode: .common)
        (lookLink, lookWindow) = (link, window)
    }

    /// Steps the `DropClipView` enclosing a native editor, through `NSClipView.scroll(to:)`, while Exact
    /// claims the drag over that editor (LLP 1094.002 D5), and stops once it no longer does. It asks after the
    /// callback's handlers ran, so a handler that hands the editor its drags back, or moves it from under the
    /// drag, stops the step it would take. A display frame passes the clip it continues, so that it never starts
    /// a claim or moves one to another clip.
    private static func followEditorEdgeScroll(over view: NSView?, at point: NSPoint, offer: Offer, continuing: DropClipView? = nil) {
        guard let view, let field = fieldView(for: view), let under = hit(at: point, in: view.window), fieldView(for: under) === field,
              let clip = enclosingDropClip(for: view), continuing.map({ $0 === clip }) ?? true,
              !resolve(view, at: point, in: view.window, offer: offer).fieldKeepsNative else {
            edgeScrollClip = nil
            edgeScrollClock = nil
            return
        }
        edgeScrollClip = clip
        stepEditorEdgeScroll(at: point)
        if edgeScrollDelta(in: clip, at: point) != .zero { owe() }
    }

    private static func enclosingDropClip(for view: NSView) -> DropClipView? {
        var scroll = view.enclosingScrollView
        while let s = scroll {
            if let clip = s.contentView as? DropClipView { return clip }
            scroll = s.enclosingScrollView
        }
        return nil
    }

    private static func edgeScrollDelta(in clip: DropClipView, at windowPoint: NSPoint) -> NSPoint {
        guard let doc = clip.documentView else { return .zero }
        let local = clip.convert(windowPoint, from: nil), b = clip.bounds, band: CGFloat = 32
        guard b.contains(local) else { return .zero }
        let axis = { (p: CGFloat, lo: CGFloat, hi: CGFloat) -> CGFloat in
            let s = p - lo, e = hi - p
            return (s < band && e < band) ? (e < s ? 1 : -1) : (s < band ? -1 : (e < band ? 1 : 0))
        }
        let canMove = { (dx: CGFloat, dy: CGFloat) in
            clip.constrainBoundsRect(NSRect(origin: NSPoint(x: b.origin.x + dx, y: b.origin.y + dy), size: b.size)).origin != b.origin
        }
        let r = clip.enclosingScrollView?.scrollRange
        let dy = axis(local.y, b.minY, b.maxY)
        if dy != 0, (r.map { $0.maxY - $0.minY > 0.5 } ?? (doc.frame.height > b.height)), canMove(0, dy) { return NSPoint(x: 0, y: dy) }
        let dx = axis(local.x, b.minX, b.maxX)
        if dx != 0, (r.map { $0.maxX - $0.minX > 0.5 } ?? (doc.frame.width > b.width)), canMove(dx, 0) { return NSPoint(x: dx, y: 0) }
        return .zero
    }

    private static func stepEditorEdgeScroll(at windowPoint: NSPoint) {
        guard let clip = edgeScrollClip, let scrollView = clip.enclosingScrollView else { edgeScrollClock = nil; return }
        let dir = edgeScrollDelta(in: clip, at: windowPoint)
        guard dir != .zero else { edgeScrollClock = nil; return }
        let now = CACurrentMediaTime(), dt = edgeScrollClock.map { min(max(now - $0, 0), 0.032) } ?? 0.016
        edgeScrollClock = now
        let step = CGFloat(dt) * 720, b = clip.bounds
        let next = clip.constrainBoundsRect(NSRect(origin: NSPoint(x: b.origin.x + dir.x * step, y: b.origin.y + dir.y * step), size: b.size)).origin
        if next != b.origin { clip.scroll(to: next); scrollView.reflectScrolledClipView(clip) }
    }

    static func frameForTesting() -> Bool {
        guard let link = lookLink else { return false }
        lookTarget.tick(link)
        return true
    }

    static func look() {
        lookLink?.invalidate()
        lookLink = nil
        guard let liveOffer = offer, let window = lastWindow else { return }
        let point = last
        let hitView = hit(at: point, in: window)
        let resolved: Resolved
        if let hitView {
            resolved = resolve(hitView, at: point, in: window, offer: liveOffer)
        } else {
            resolved = Resolved(verdict: .cancel, target: nil, winner: nil, chain: [], presenter: nil, fieldOwnedByExact: false, fieldKeepsNative: false, rule: .omitted, reject: [])
        }
        let next = resolved.chain
        let crossings = Dictionary((next + entered).map { (ObjectIdentifier($0), $0.dragLine(point, held: flags)) }, uniquingKeysWith: { first, _ in first })
        let renewals = Dictionary(next.map { (ObjectIdentifier($0), $0.renewals) }, uniquingKeysWith: { first, _ in first })
        let typesJSON = liveOffer.typesJSON
        let records = next.filter { $0.handlers.contains("dragover") }.map { node -> (NodeView, Shown, String) in
            let payload = node.dragLine(point, held: flags) + "\n" + (resolved.winner === node ? "copy" : "none") + "\n" + typesJSON
            return (node, Shown(node), payload)
        }
        update(next, at: point, in: window, records: crossings, renewals: renewals)
        for node in entered { visitTypes[ObjectIdentifier(node)] = typesJSON }
        let hears = { (node: NodeView, shown: Shown) in
            Shown(node) == shown && entered.contains(where: { $0 === node }) && !held.contains(ObjectIdentifier(node)) && !node.inert
                && !node.disabled && node.handlers.contains("dragover")
        }
        for (node, shown, payload) in records where hears(node, shown) && heard[ObjectIdentifier(node)] != payload {
            own?.starting()
            guard hears(node, shown) else { continue }
            heard[ObjectIdentifier(node)] = payload
            node.presenter?.dragHoverEvent(node, 71, payload) { hears($0, shown) }
        }
        if let clip = edgeScrollClip { followEditorEdgeScroll(over: hit(at: point, in: window), at: point, offer: liveOffer, continuing: clip) }
    }

    static func left(_ presenter: Presenter) {
        guard owner === presenter || lastWindow == nil || entered.contains(where: { $0.presenter === presenter || $0.window == nil }) else { return }
        if offer != nil || !entered.isEmpty { ended() }
    }

    private static func lookEnded() {
        lookPaused()
        heard = [:]
    }

    private static func lookPaused() {
        lookLink?.invalidate()
        lookLink = nil
        offer = nil
        edgeScrollClip = nil
        edgeScrollClock = nil
    }

    package static func exited(_ view: NSView, _ info: NSDraggingInfo?) {
        subsetApplied[ObjectIdentifier(view)] = nil
        guard let info, carries(info), sequence == info.draggingSequenceNumber, reporter.map({ $0 === view }) != false else { return }
        turn &+= 1
        let mine = turn, point = info.draggingLocation
        let liveOffer = inspectOffer(info)
        offer = liveOffer
        let resolved = resolve(view, at: point, in: view.window, offer: liveOffer)
        update(resolved.chain, at: point, in: view.window)
        lookPaused()
        guard !entered.isEmpty else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { if turn == mine { update([], at: last, in: lastWindow) } }
    }

    /// A destination's `performDragOperation` at `view`: true when Exact took the drop, at once or with
    /// promised files still coming; false when Exact owned the target or the field, and refused the drop
    /// or failed it; `nil` when no node claimed it, and a native field may run `super.performDragOperation`
    /// and settle `OwnDrag`.
    package static func perform(_ view: NSView, _ info: NSDraggingInfo) -> Bool? {
        turn &+= 1
        lookEnded()
        subsetApplied[ObjectIdentifier(view)] = nil
        savedDragImages[info.draggingSequenceNumber] = nil
        let point = info.draggingLocation
        let liveOffer = inspectOffer(info)
        let carried = liveOffer.carries
        let previous = (last, lastWindow)
        let resolved = resolve(view, at: point, in: view.window, offer: liveOffer)
        let target = resolved.winner
        let line = target?.dragLine(point)
        let targetId = target?.id
        let targetShown = target.map(Shown.init)
        let now = carried ? resolved.chain : entered
        let records = Dictionary((now + entered).map { (ObjectIdentifier($0), $0.dragLine(at($0, point, in: view.window, previous))) },
                                 uniquingKeysWith: { first, _ in first })
        let renewals = Dictionary(now.map { (ObjectIdentifier($0), $0.renewals) }, uniquingKeysWith: { first, _ in first })
        followOwn(info)
        offer = liveOffer
        // A synchronous drop runs before the leave of a sibling the release crossed (LLP 1094.002 D3).
        let crossed: [LeaveRecord] = carried
            ? update(now, at: point, in: view.window, records: records, renewals: renewals, deferLeaves: target != nil)
            : []
        guard let target, let line, let id = targetId, let takerShown = targetShown else {
            let capturedTypes = visitTypes
            heldEnters(at: point, records: records)
            ended(records: records, leavingTypes: capturedTypes)
            // Refuse the drop without `super` over a field Exact owns, by its own `drop` or an enclosing node's claim
            if resolved.fieldOwnedByExact {
                ownDrag(for: info)?.dropped(delivered: false)
                return false
            }
            // Leave `OwnDrag` unsettled here, so that a native field can run `super.performDragOperation` first (LLP 1094.002 D4)
            return nil
        }

        let releaseRule = resolved.rule
        let releaseReject = resolved.reject
        let releaseTypes = liveOffer.types
        let releaseTypesJSON = liveOffer.typesJSON
        heldEnters(at: point, records: records)

        let own = self.own ?? ownDrag(for: info)
        let claimed = claim(target, records: records, point: point, typesJSON: releaseTypesJSON)
        var others = crossed.filter { $0.node !== target } + claimed.others
        func leaveOthers() {
            let owed = others
            others.removeAll()
            leave(owed)
        }

        // Land `OwnDrag` once for this `loads()`, in the completion's `defer` (LLP 1094.002 D4)
        own?.loads()
        var landed: Bool?, delayed = false, loading = true
        receive(info, rule: releaseRule, reject: releaseReject, for: target.presenter?.session) { files, text, url, items in
            loading = false
            own?.starting()
            let live = target.presenter?.views[id] === target && Shown(target) == takerShown && target.handlers.contains("drop")
                && !target.inert && !target.disabled
            let settled: (Bool) -> Void = { delivered in
                defer { own?.landed(delivered: delivered) }
                leaveOthers()
                if !delivered, let takerLeave = claimed.taker {
                    leave([takerLeave])
                }
                if delayed { lands([takerShown]) }
                landed = delivered
            }
            if live { target.drop(files, text: text, url: url, types: releaseTypes, items: items, line: line, settled: settled) } else { settled(false) }
        }
        guard let landed else {
            delayed = true
            waits([takerShown])
            // Promises start before these leaves. An in-hand payload keeps drop-first order even across a batch.
            if loading && !others.isEmpty {
                own?.starting()
                leaveOthers()
            }
            return true
        }
        return landed
    }

    /// Settles a drop no node claimed on a destination other than a field (`DropClipView`, `NodeView`)
    package static func unclaimedDrop(_ info: NSDraggingInfo) {
        ownDrag(for: info)?.dropped(delivered: false)
    }

    /// Settles `OwnDrag` by what a native field's `super.performDragOperation(_:)` returned (LLP 1094.002 D4)
    static func nativeFieldPerformed(_ info: NSDraggingInfo, delivered: Bool) {
        ownDrag(for: info)?.dropped(delivered: delivered)
    }

    /// A field's `performDragOperation`: Exact's answer as `perform` gives it, a successful one kept for the field's
    /// conclusion, which AppKit sends only after a successful perform
    static func performOnField(_ field: NSView, _ info: NSDraggingInfo) -> Bool? {
        let taken = perform(field, info)
        performedOnField = taken == true ? (info.draggingSequenceNumber, ObjectIdentifier(field)) : nil
        return taken
    }

    /// Whether Exact performed the drop `field` concludes, as AppKit concludes a drop with the destination whose
    /// `performDragOperation` answered it, whatever the bindings say by then
    static func performed(on field: NSView, _ info: NSDraggingInfo?) -> Bool {
        guard let info, let done = performedOnField else { return false }
        return done.sequence == info.draggingSequenceNumber && done.field == ObjectIdentifier(field)
    }

    /// A field's `concludeDragOperation`: a drop Exact performed there concludes as Exact's, spending its record,
    /// and any other drop the field performed concludes through `native`, AppKit's own
    static func concludeOnField(_ field: NSView, _ info: NSDraggingInfo?, native: () -> Void) {
        if performed(on: field, info) { performedOnField = nil } else { native() }
    }

    /// Whether Exact claims the drag over `view`
    static func takes(_ view: NSView, _ info: NSDraggingInfo?) -> Bool {
        guard let info else { return false }
        let liveOffer = inspectOffer(info)
        let resolved = resolve(view, at: info.draggingLocation, in: view.window, offer: liveOffer)
        return resolved.verdict == .copy || resolved.fieldOwnedByExact
    }

    /// A field's `prepareForDragOperation`: true when Exact takes the drag, false when Exact refuses
    /// it and the field calls no `super`, and `nil` when the field handles it natively
    package static func prepare(_ view: NSView, _ info: NSDraggingInfo) -> Bool? {
        let liveOffer = inspectOffer(info)
        let resolved = resolve(view, at: info.draggingLocation, in: view.window, offer: liveOffer)
        if resolved.verdict == .copy { return true }
        if resolved.fieldOwnedByExact { return false }
        return nil
    }

    /// Each node hears its `dragleave` while still mounted (`presenter.views[id]`) and
    /// showing the same item (`renewals`) (LLP 1094.002 D3)
    static func leave(_ leaves: [LeaveRecord]) {
        for rec in leaves where rec.node.renewals == rec.renewals {
            rec.node.presenter?.dragHoverEvent(rec.node, 56, rec.line + "\n" + rec.typesJSON, leaveAfter: rec.enter) {
                $0.handlers.contains("dragleave")
            }
        }
    }

    /// Close the hover chain before running any release action. Only a failed delivery owes the taker's leave.
    static func claim(
        _ target: NodeView, records: [ObjectIdentifier: String], point: NSPoint, typesJSON: String
    ) -> (others: [LeaveRecord], taker: LeaveRecord?) {
        var others: [LeaveRecord] = [], taker: LeaveRecord?
        for node in entered where node.handlers.contains("dragleave") {
            let key = ObjectIdentifier(node)
            let record = LeaveRecord(node: node, line: records[key] ?? node.dragLine(point),
                                     renewals: node.renewals, typesJSON: visitTypes[key] ?? typesJSON, enter: sentEnters[key])
            if node === target { taker = record } else { others.append(record) }
        }
        ended(dropped: true)
        return (others, taker)
    }

    // MARK: Reading at release, as `dropAccept` admits (LLP 1094.002 D1, D4)

    /// The file URL to mint for `url` when `rule` takes it, else none (LLP 1094.002 D4). Under a MIME
    /// type or an ending, a symbolic link is resolved once, so its MIME types, its name (none for a
    /// document package) and the URL handed to minting all come from the same target, and a plain
    /// folder, a dangling link or a missing file is refused whatever its name says.
    static func acceptedFileURL(_ url: URL, rule: DragAccept.DropAcceptRule) -> URL? {
        switch rule {
        case .omitted: return url
        case .none: return nil
        case .tokens(let tokens):
            if tokens.contains(.files) { return url }
            guard let resolved = resolveFile(of: url) else { return nil }
            return rule.allowsFile(mimes: resolved.mimes, name: resolved.name) ? resolved.url : nil
        }
    }

    private static func promiseEligible(_ pf: PhysicalItemFiles, rule: DragAccept.DropAcceptRule) -> Bool {
        guard rule.allowsAnyFile else { return false }
        switch rule {
        case .omitted: return true
        case .none: return false
        case .tokens(let tokens):
            if tokens.contains(.files) { return true }
            if pf.promiseMimes.contains(where: { rule.allowsFileMime($0) }) { return true }
            // Without an ending, an untyped promise stays eligible as before. With an ending, both
            // an untyped promise and an ending-only match are provisional, so a matching file URL on
            // the same item wins at once instead of starting the promise.
            if tokens.contains(where: \.isEnding) {
                return pf.url.map { acceptedFileURL($0, rule: rule) != nil } != true
            }
            return pf.promiseMimes.isEmpty
        }
    }

    static func receive(
        _ info: NSDraggingInfo,
        rule: DragAccept.DropAcceptRule = .omitted,
        reject: [String] = [],
        for session: ExactSession?,
        done: @escaping ([URL], String, String, [DragAccept.DecodedCustomItem]) -> Void
    ) {
        let (physicalFiles, fallbackFiles) = collectPhysicalFiles(info)
        var found: [Int: [(url: URL, sortName: String)]] = [:], promises: [(Int, NSFilePromiseReceiver)] = []
        if rule.allowsAnyFile {
            let entries: [(Int, PhysicalItemFiles)] = !physicalFiles.isEmpty
                ? physicalFiles.sorted { $0.key < $1.key }
                : fallbackFiles.sorted { $0.0 < $1.0 }
            // For each item, its promise before its file URL, as `inspectOffer` reads them; only promises the rule admits start (LLP 1094.002 D4)
            for (index, pf) in entries {
                if let promise = pf.promise, promiseEligible(pf, rule: rule) {
                    promises.append((index, promise))
                    found[index] = []
                } else if let url = pf.url, let accepted = acceptedFileURL(url, rule: rule) {
                    found[index] = [(accepted, url.lastPathComponent)]
                }
            }
        }

        let pbItems = info.draggingPasteboard.pasteboardItems ?? []
        var texts: [String] = [], link = ""
        if rule.allowsText || rule.allowsUrl {
            for (index, item) in pbItems.enumerated() {
                guard itemExposesWords(item, hasFile: physicalFiles[index] != nil) else { continue }
                if rule.allowsText, let text = item.string(forType: .string), !text.isEmpty { texts.append(text) }
                if rule.allowsUrl, link.isEmpty, let url = item.string(forType: .URL), URL(string: url).map({ !$0.isFileURL }) == true { link = url }
            }
        }
        let text = texts.joined(separator: "\n")

        // Custom data, from the first 256 items only (LLP 1094.002 D1)
        var decodedCustom: [DragAccept.DecodedCustomItem] = []
        if rule.acceptsCustom {
            if pbItems.count > DragAccept.maxDropCustomItems {
                session?.log("drop: skipped \(pbItems.count - DragAccept.maxDropCustomItems) custom items past the \(DragAccept.maxDropCustomItems)-item limit")
            }
            for (index, item) in pbItems.prefix(DragAccept.maxDropCustomItems).enumerated() {
                let offered: [String] = item.types.compactMap { DragAccept.fromAppleCustomType($0.rawValue) }
                guard let winner = rule.winningCustomType(from: offered), let appleId = DragAccept.appleCustomType(winner) else { continue }
                guard let data = item.data(forType: .init(appleId)) else {
                    session?.log("drop: custom item \(index) (\(winner)) did not arrive")
                    continue
                }
                if data.count > DragAccept.maxCustomDataBytes {
                    session?.log("drop: custom item \(index) (\(winner)) exceeds 64 KiB")
                    continue
                }
                guard let str = DragAccept.decodeStrictUTF8(data) else {
                    session?.log("drop: custom item \(index) (\(winner)) is not valid UTF-8")
                    continue
                }
                decodedCustom.append(DragAccept.DecodedCustomItem(index: index, customType: winner, data: str))
            }
        }
        let (admittedItems, skippedBudget) = DragAccept.filterAndBudgetCustomItems(decodedCustom, reject: reject)
        if skippedBudget > 0 {
            session?.log("drop: skipped \(skippedBudget) custom items past the 1 MiB limit")
        }

        var names: [Int: [String]] = [:]
        let files = {
            found.keys.sorted().flatMap { index in
                (found[index] ?? [])
                    .compactMap { entry in acceptedFileURL(entry.url, rule: rule).map { ($0, entry.sortName) } }
                    .sorted {
                        (names[index]?.firstIndex(of: $0.1) ?? .max)
                            < (names[index]?.firstIndex(of: $1.1) ?? .max)
                    }
                    .map(\.0)
            }
        }

        guard !promises.isEmpty, let session else { return done(files(), text, link, admittedItems) }
        let folder = stagingRoot.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        PastedImages.held(folder, by: session)
        var pending = 0
        var startedAll = false
        var settled = false
        for (index, promise) in promises {
            promise.receivePromisedFiles(atDestination: folder, options: [:], operationQueue: promiseQueue) { url, error in
                let staged: URL?
                let failure: String?
                if let error {
                    staged = nil
                    failure = "drop: a promised file did not arrive: \(error.localizedDescription)"
                } else if let accepted = acceptedFileURL(url, rule: rule) {
                    var copyError: String?
                    staged = stagePromisedFile(accepted, from: url, in: folder) { copyError = $0 }
                    failure = copyError
                } else {
                    try? FileManager.default.removeItem(at: url)
                    staged = nil
                    failure = nil
                }
                DispatchQueue.main.async {
                    guard !settled else {
                        if let staged, staged != url { try? FileManager.default.removeItem(at: staged.deletingLastPathComponent()) }
                        return
                    }
                    if let failure { session.log(failure) }
                    if let staged { found[index, default: []].append((staged, url.lastPathComponent)) }
                    pending -= 1
                    if startedAll && pending == 0 {
                        settled = true
                        done(files(), text, link, admittedItems)
                    }
                }
            }
            // AppKit fills `NSFilePromiseReceiver.fileNames` once `receivePromisedFiles` starts
            let named = promise.fileNames
            names[index] = named
            pending += max(1, named.count)
        }
        startedAll = true
        if pending == 0 && !settled {
            settled = true
            done(files(), text, link, admittedItems)
        }
    }

    static let stagingRoot = FileManager.default.temporaryDirectory.appendingPathComponent("exact-dropped", isDirectory: true)

    /// Whether `url` itself resides inside `stagingRoot`, normalizing system directory links (`/var` and
    /// `/private/var`) without following a symbolic link at `url`'s own leaf.
    static func isStaged(_ url: URL) -> Bool {
        guard url.isFileURL else { return false }
        let root = stagingRoot.resolvingSymlinksInPath().standardizedFileURL.path
        let parent = url.deletingLastPathComponent().resolvingSymlinksInPath().standardizedFileURL.path
        return parent == root || parent.hasPrefix(root + "/")
    }

    /// Copies an accepted promised symbolic link's resolved target into `folder` under its resolved
    /// name and removes the link, regardless of which `dropAccept` token admitted it, so promised
    /// files stay session-scoped copies under `stagingRoot` and never enter `keepDocument` or Open
    /// Recent (LLP 1094.002 D4). A non-link (`accepted == promised` and not a link) stays in place.
    private static func stagePromisedFile(_ accepted: URL, from promised: URL, in folder: URL, log: (String) -> Void) -> URL? {
        let target: URL
        if accepted != promised {
            target = accepted
        } else {
            var probe = promised
            probe.removeAllCachedResourceValues()
            guard (try? probe.resourceValues(forKeys: [.isSymbolicLinkKey]))?.isSymbolicLink == true else {
                return accepted
            }
            var resolved = promised.resolvingSymlinksInPath()
            resolved.removeAllCachedResourceValues()
            guard let values = try? resolved.resourceValues(forKeys: [.isSymbolicLinkKey, .isRegularFileKey, .isDirectoryKey]),
                  values.isSymbolicLink != true,
                  values.isRegularFile == true || values.isDirectory == true else {
                try? FileManager.default.removeItem(at: promised)
                log("drop: \(promised.lastPathComponent) could not be resolved")
                return nil
            }
            target = resolved
        }
        assert(isStaged(folder.appendingPathComponent("probe")), "promise staging folder must reside inside stagingRoot")
        let place = folder.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let copy = place.appendingPathComponent(target.lastPathComponent)
        do {
            try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
            try FileManager.default.copyItem(at: target, to: copy)
            try? FileManager.default.removeItem(at: promised)
            assert(isStaged(copy), "staged promised copy must reside inside stagingRoot")
            return copy
        } catch {
            try? FileManager.default.removeItem(at: place)
            try? FileManager.default.removeItem(at: promised)
            log("drop: \(target.lastPathComponent) could not be copied: \(error.localizedDescription)")
            return nil
        }
    }

    private static let promiseQueue: OperationQueue = {
        let queue = OperationQueue()
        queue.qualityOfService = .userInitiated
        return queue
    }()

    static func renewed(_ view: NodeView) {
        let key = ObjectIdentifier(view)
        entered.removeAll { $0 === view }
        visitTypes[key] = nil
        sentEnters[key] = nil
        held.remove(key)
        waiting = waiting.filter { $0.key.view != key }
    }

    package static func ended(_ info: NSDraggingInfo) {
        SpringLoadMac.ended(sequence: info.draggingSequenceNumber)
        savedDragImages[info.draggingSequenceNumber] = nil
        subsetApplied.removeAll()
        guard sequence == info.draggingSequenceNumber else { return }
        ended()
    }

    static func ended(dropped: Bool = false, records: [ObjectIdentifier: String] = [:], leavingTypes: [ObjectIdentifier: String] = [:]) {
        turn &+= 1
        let endedSeq = sequence
        own = nil
        (sequence, reporter, agentPayload, owner) = (nil, nil, nil, nil)
        subsetApplied.removeAll()
        if let endedSeq { savedDragImages[endedSeq] = nil }
        SpringLoadMac.ended(sequence: endedSeq)
        lookEnded()
        if dropped {
            entered = []
            visitTypes = [:]
            sentEnters = [:]
        } else if !entered.isEmpty {
            update([], at: last, in: lastWindow, records: records, leavingTypes: leavingTypes)
            visitTypes = [:]
            sentEnters = [:]
        }
    }

    private static func followOwn(_ info: NSDraggingInfo) {
        guard let drag = ownDrag(for: info) else { return }
        guard own !== drag else { return }
        own = drag
        drag.owes({ if own === drag { ended() } }, by: side)
    }

    // MARK: Agent drag helpers

    static func agentEnter(at point: NSPoint, in window: NSWindow, owner presenter: Presenter? = nil) {
        turn &+= 1
        let (chain, under) = under(point, in: window)
        owner = presenter ?? under
        let next: [NodeView]
        if let liveOffer = offer, let hitView = hit(at: point, in: window) {
            next = resolve(hitView, at: point, in: window, offer: liveOffer).chain
        } else {
            next = chain
        }
        update(next, at: point, in: window)
    }

    static func agentOfferForRelease(_ liveOffer: Offer) {
        offer = liveOffer
    }

    static func agentRelease(at point: NSPoint, in window: NSWindow, owner presenter: Presenter? = nil) -> (records: [ObjectIdentifier: String], crossingLeaves: [LeaveRecord]) {
        turn &+= 1
        let liveOffer = offer
        lookPaused()
        offer = liveOffer
        if let presenter { owner = presenter }
        let next: [NodeView]
        if let liveOffer, let hitView = hit(at: point, in: window) {
            next = resolve(hitView, at: point, in: window, offer: liveOffer).chain
        } else {
            next = chain(at: point, in: window)
        }
        let records = Dictionary((next + entered).map { (ObjectIdentifier($0), $0.dragLine(point)) }, uniquingKeysWith: { first, _ in first })
        let crossingLeaves = update(next, at: point, in: window, records: records, deferLeaves: true)
        heldEnters(at: point, records: records)
        offer = nil
        return (records, crossingLeaves)
    }

    static func agentHover(at point: NSPoint, in window: NSWindow, offer liveOffer: Offer, owner: Presenter? = nil) {
        offer = liveOffer
        flags = NSEvent.modifierFlags
        agentEnter(at: point, in: window, owner: owner)
        look()
    }

    static func agentHover(at point: NSPoint, in window: NSWindow, files: Bool, owner: Presenter? = nil) {
        let items = files ? [DragAccept.OfferItem(hasFile: true)] : [DragAccept.OfferItem(hasText: true)]
        agentHover(at: point, in: window, offer: Offer(items: items, carries: true, hasFiles: files, copy: true), owner: owner)
    }
}
#endif
