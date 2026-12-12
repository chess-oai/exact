#if os(iOS) || os(tvOS)
import ExactKit
import UIKit

/// A header's search field as UIKit's search controller (LLP 1075.003
/// §9.6): text, focus and blur go to the authored field's handlers.
final class HeaderSearch: NSObject, UISearchBarDelegate, UISearchControllerDelegate, UITextFieldDelegate {
    let controller: UISearchController
    var paired: Bool {
        #if os(iOS)
        results != nil
        #else
        false
        #endif
    }
    #if os(iOS)
    let results: HeaderSearchResults?
    let resultsContainer: UIViewController?
    var placesResultsInDetail: Bool { resultsContainer != nil }
    /// The detail session: from the search's presentation until its close, through covers and folds that make UIKit
    /// deactivate the controller (LLP 1127.000 D3).
    private(set) var open = false
    /// The snapshot over N1's swap, until the search's move begins (`swapAlongTransition`)
    private var fading: UIView?
    /// Whether the results hold the detail column: from the search's presentation until the person's close begins, so
    /// the detail they covered comes back as UIKit dismisses the search (LLP 1127.000 D2). A cover or fold dismissal
    /// keeps them there until it settles.
    var resultsHoldDetail: Bool { open && pairedClose.map { $0.cause == .cover } ?? true }
    /// The bar's text through a cover or a fold, until the owner shows again: what the bar showed as the move began,
    /// then what the person typed or the app wrote. UIKit may empty the bar, end the field's editing or deactivate
    /// the controller meanwhile, and the host activates it again with this text (`restoreActivationAfterPosture`).
    private var textThroughMove: String?
    /// The field was editing as a fold began: give it editing back once it shows (`restoreEditingAfterPosture`).
    private var restoreEditing = false
    /// The field's selection as a fold began, as offsets from the start of its text.
    private var savedSelection: (start: Int, end: Int)?
    /// What clears the field reads it again on the main queue's next turn (`fieldResized`).
    private var fieldOwed = false
    var hasDeferredPostureRestore: Bool { textThroughMove != nil || restoreEditing || savedSelection != nil }
    package var shownField: UITextField { bindEditor() }
    #endif
    private weak var hostRef: NavigationHost?
    var host: NavigationHost? {
        get { hostRef?.livePresenter != nil ? hostRef : nil }
        set { hostRef = newValue }
    }
    /// The field's placeholder is drawn in an authored colour, not UIKit's.
    var paintsPlaceholder = false
    /// The field's bound `value` as `setValue` last took it on iOS, shown or still owed (`valueOwed`); on tvOS, the
    /// value a close restored.
    var value: String?
    /// The search bar's fields whose text Exact drew in the field's own colour or the design's FieldText, and those it
    /// filled with the design's Field over UIKit's capsule: each is reset once the colour goes unsaid, since the search
    /// bar can show again a field it showed before (the folded iPhone Duo's collapsed one).
    private let inked = NSHashTable<UITextField>.weakObjects(), grounded = NSHashTable<UITextField>.weakObjects()
    /// Whether a removed header field on a covered active search waits for the push to cover it before detaching.
    var detachAfterCover = false
    /// The scope bar's tabs, and the segment last chosen or set (LLP 1134 D3).
    var scopeTabs: [UInt32] = [], scopeIDs: [String?] = [], scopeSettled: Int?
    weak var scopeList: NodeView?
    /// UIKit's field's text: the node's own colour, else the design's
    /// FieldText where it overrides it, else UIKit's (LLP 1115 D4, LLP 1121
    /// D9); and its fill, the design's Field where it overrides it. Set
    /// again on a live retheme.
    func ink() {
        #if !os(tvOS)
        guard let field else { return }
        let text = controller.searchBar.searchTextField
        // The field's own tint is its node's accent: its text, placeholder and caret in the tint resolve by it
        text.tintColor = field.ownAccent
        // Any `backgroundColor`, nil too, replaces UIKit's capsule (iOS 26, measured): written only where a design names a Field, cleared (unfilled) only where one was.
        if let ground = field.fieldGroundColor { text.backgroundColor = ground; grounded.add(text) }
        else { for painted in grounded.allObjects { painted.backgroundColor = nil }; grounded.removeAllObjects() }
        if field.usesTextColor || ThemeRoles.color("FieldText", in: field) != nil {
            text.textColor = field.fieldInk
            inked.add(text)
        } else {
            for painted in inked.allObjects { painted.textColor = .label }
            inked.removeAllObjects()
        }
        #endif
    }
    /// Writes what the authored field says of the search bar's field: its placeholder, its test id and its name.
    /// `fresh` writes the placeholder even where the authored one is unchanged, for a field UIKit made since.
    func dress(fresh: Bool = false) {
        #if os(iOS)
        guard let field, let presenter = host?.presenter else { return }
        let bar = controller.searchBar, text = bar.searchTextField
        let placeholder = field.props["placeholder"] ?? ""
        // Unsaid, the placeholder is the search field's own, which UIKit
        // draws darker than an ordinary field's `placeholderText`; an
        // authored `::placeholder` colour or theme role wins (LLP 1104 D3).
        if field.placeholderColor != nil || ThemeRoles.color("placeholder", in: presenter.root) != nil {
            field.applyPlaceholder(text)
            paintsPlaceholder = true
        } else if fresh || paintsPlaceholder || bar.placeholder != placeholder {
            paintsPlaceholder = false
            text.attributedPlaceholder = nil
            bar.placeholder = placeholder
        }
        // The field itself, which XCUITest finds as a search field and a
        // person types in, carries the test id (LLP 1116 D2).
        if text.accessibilityIdentifier != field.props["testId"] { text.accessibilityIdentifier = field.props["testId"] }
        // Its name is the field's `aria-label`, as an `input`'s is; with none, UIKit's (the placeholder).
        if text.accessibilityLabel != field.props["accessibilityLabel"] { text.accessibilityLabel = field.props["accessibilityLabel"] }
        #endif
    }
    weak var field: NodeView? {
        didSet {
            if oldValue !== field {
                #if os(iOS)
                if oldValue?.headerSearch === self { oldValue?.headerSearch = nil }
                dropHeldValue()
                #endif
                emptyingCloseRevision = nil
            }
            #if os(iOS)
            field?.headerSearch = self
            bindEditor()
            field?.applyFieldDirection()
            #endif
        }
    }
    private weak var textDelegate: UITextFieldDelegate?
    #if os(iOS)
    private weak var boundEditor: UISearchTextField?
    /// Watches the search field's layer bounds while a paired search may float it above the keys: UIKit moves and
    /// widens that field on animations of its own that lay none of the session's views out, so what clears it reads it
    /// again without adding any view to UIKit's hierarchy.
    var editorBoundsObservation: NSKeyValueObservation?
    enum CloseCause { case host, cover, agent, cancelButton, uikit }
    private struct Close {
        let presentation: Int
        let queryRevision: Int
        let boundValue: String
        var cause: CloseCause
        let projection: UInt64
    }
    /// The close in flight, from its first report until the controller is inactive and settled (`settlePairedClose`).
    private var pairedClose: Close?
    /// UIKit has already reported `didDismissSearchController` for `pairedClose`, awaiting the next projection pass.
    private var closeDismissed = false
    /// Text written by a script (`setRangeText`) while a close is in flight, restored if UIKit empties the bar.
    private var scriptText: String?
    /// The bar has yet to take `value`: text was marked, or a close was in flight, when the app wrote it.
    private var valueOwed = false
    /// Watches the main run loop for a composition's end while `value` is owed over marked text.
    private var compositionObserver: CFRunLoopObserver?
    #endif
    private var editingCompletion: (value: String, finish: () -> Void)?
    /// Counts the query's changes, the person's edits and the app's writes: a close empties only the query it began with.
    private var queryRevision = 0
    /// `queryRevision` as the person's close began, when that close takes UIKit's emptying of the field, the platform's
    /// default, to the app; nil while no such close is in flight.
    private var emptyingCloseRevision: Int?
    /// The person's close still takes UIKit's emptying to the app: nothing wrote or replaced the text since it began.
    private var closeEmpties: Bool { emptyingCloseRevision == queryRevision }
    /// The bar's text as a close began. UIKit empties its bar before editing ends, and a close that keeps the text
    /// commits this and puts it back (`restoreBarText`).
    private var closingText: String?
    /// The host closes the search itself (`close()`) until UIKit has dismissed it: no `cancel`, and the text stays.
    private var closingItself = false
    init(host: NavigationHost, resultsOwner: RouteController? = nil, detailPlacement: Bool = false) {
        self.hostRef = host
        #if os(iOS)
        let results = resultsOwner.map { HeaderSearchResults(host: host, owner: $0) }
        self.results = results
        let container = detailPlacement && results != nil ? UIViewController() : nil
        resultsContainer = container
        controller = SearchControllerIOS(searchResultsController: container ?? results)
        #else
        controller = UISearchController(searchResultsController: nil)
        #endif
        super.init()
        controller.searchBar.delegate = self
        controller.delegate = self
        #if os(iOS)
        controller.searchResultsUpdater = self
        (controller as? SearchControllerIOS)?.willMove = { [weak self] transition in self?.fade(along: transition) }
        bindEditor()
        if results != nil { controller.showsSearchResultsController = false }
        #endif
        controller.obscuresBackgroundDuringPresentation = false
        if !paired { controller.hidesNavigationBarDuringPresentation = true }
    }

    #if os(iOS)
    @discardableResult
    func bindEditor() -> UISearchTextField {
        let editor = controller.searchBar.searchTextField
        let fresh = boundEditor !== editor
        if fresh || editor.delegate !== self {
            boundEditor = editor
            if editor.delegate !== self { textDelegate = editor.delegate; editor.delegate = self }
        }
        if editor.pasteDelegate !== field { editor.pasteDelegate = field }
        // A field UIKit made since (the search bar takes a new one as its search opens in the toolbar on the folded
        // iPhone Duo) gets the authored field's direction, ink, placeholder and name, which UIKit does not carry over
        if fresh {
            field?.applyFieldDirection()
            ink()
            dress(fresh: true)
            editorBoundsObservation = paired ? editor.layer.observe(\.bounds, options: [.old, .new]) { [weak self] _, change in
                guard change.oldValue?.size != change.newValue?.size else { return }
                self?.fieldResized()
            } : nil
        }
        return editor
    }

    /// UIKit resized the field while the search is open, where it may float above the keys: what clears the field reads
    /// it again on the main queue's next turn, after UIKit's layout. A resize while that turn is owed adds nothing,
    /// since the turn reads the field as it is then.
    func fieldResized() {
        guard field != nil, controller.isActive, !fieldOwed else { return }
        fieldOwed = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            fieldOwed = false
            guard field != nil else { return }
            host?.presenter.owners.publish()
        }
    }

    func bindResults(in owner: RouteController, field: NodeView) {
        guard let results, let host else { return }
        results.bind(host.searchResult(named: field.props["accessibilityControls"], in: owner.node))
        results.update(self)
    }

    /// Why the bar takes the field's `value`: the bar's projection, or the app's write of it.
    enum ValueSource { case projection, write }

    /// A batch wrote the field's `value`: the bar takes it once the batch is applied, so what UIKit does for the bar's
    /// new text finds the whole batch in the tree.
    package func valueWritten() {
        host?.presenter.afterBatch { [weak self] in
            guard let self, let field, host?.presenter.views[field.id] === field else { return }
            setValue(field.props["value"] ?? "", from: .write)
        }
    }

    /// Shows `query`, the field's bound value, when the app assigned it since the bar last took one: a value that
    /// differs, or a write of the same text. Otherwise what the person typed stands, in a field that edits or not
    /// (docs/contract-grammar.md, "leave the draft visible"). Over marked text the value stays owed unless the app
    /// writes the text already shown. A close defers writes until it ends or a reopen supersedes it.
    func setValue(_ query: String, from source: ValueSource = .projection) {
        let wrote = source == .write || value.map { $0.utf16.elementsEqual(query.utf16) } != true
        if wrote {
            queryRevision += 1
            scriptText = nil
        }
        value = query
        if dismissing {
            if wrote { valueOwed = true }
            return
        }
        let editor = bindEditor()
        guard wrote || valueOwed else { return }
        // From here the value is the bar's text, shown or owed over marked text. It replaces the text a close kept,
        // which is still set while the app's `cancel` runs (`settlePairedClose`), and the text a move keeps.
        closingText = nil
        if textThroughMove != nil { textThroughMove = query }
        let differs = !(controller.searchBar.text ?? "").utf16.elementsEqual(query.utf16)
        if editor.markedTextRange != nil || field.map({ host?.presenter.fieldSelections.holdsCompositionValue($0) == true }) == true {
            if wrote && !differs { dropHeldValue() }
            else if differs || valueOwed { holdValueDuringComposition() }
        } else {
            dropHeldValue()
            field?.toldText = nil
            if differs { writeBarText(query, rewrite: true) }
            // No projection follows a write the bar takes itself (`valueWritten`), and a write may drop a held value
            // the hiding read.
            applyClosedHiding()
        }
    }

    /// A closed bar hides on scroll by the text it shows (`applyHiding`), so each change to that text applies it: the
    /// person's edit, which the app may hear without writing the field's value, and the app's write. An open bar's
    /// hiding is applied as it closes.
    private func applyClosedHiding() {
        guard !dismissing, !controller.isActive, !controller.isBeingPresented, !controller.isBeingDismissed else { return }
        applyHiding()
    }

    /// The text the bar holds: what it shows, or the value it owes over marked text.
    private var heldText: String { (valueOwed ? value : nil) ?? controller.searchBar.text ?? "" }

    /// Writing the bar's text must not report its caret move as the person's selection; an app's
    /// rewrite carries the caret through the changed middle and clears native undo actions as a page
    /// field does (`NodeView.replaceFieldText`).
    private func writeBarText(_ text: String, rewrite: Bool = false) {
        let editor = controller.searchBar.searchTextField
        let assign: (String) -> Void = { [self] in controller.searchBar.text = $0 }
        let apply = { [self] in
            if rewrite, let field {
                field.replaceFieldText(text, in: editor, write: assign)
            } else {
                editor.undoManager?.removeAllActions()
                assign(text)
            }
        }
        if let host {
            host.presenter.fieldSelections.quietly(apply)
        } else {
            apply()
        }
    }

    /// Fills the bar UIKit emptied for a close or a move: with a value the app wrote meanwhile, else with `text`, what
    /// the bar showed before it, a draft included. `nil` leaves the bar as it is.
    private func restoreBarText(_ text: String?) {
        if valueOwed {
            scriptText = nil
            flushOwedValue()
        } else if let script = scriptText {
            scriptText = nil
            if !(controller.searchBar.text ?? "").utf16.elementsEqual(script.utf16) {
                writeBarText(script)
            }
        } else if let text, !(controller.searchBar.text ?? "").utf16.elementsEqual(text.utf16) {
            writeBarText(text)
        }
    }

    /// Owes `value` over marked text and watches the main run loop for the composition's end: UIKit sends no editing
    /// change when marked text is committed as it stands (`Replacement.swift`, `endComposition`).
    private func holdValueDuringComposition() {
        valueOwed = true
        guard compositionObserver == nil else { return }
        let activities = CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue
        let observer = CFRunLoopObserverCreateWithHandler(nil, activities, true, 0) { [weak self] _, _ in
            self?.flushOwedValue()
        }
        compositionObserver = observer
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }

    /// Clears the hold when the bar takes the value, the field changes, or a script replaces the text.
    private func dropHeldValue() {
        valueOwed = false
        if let compositionObserver { CFRunLoopObserverInvalidate(compositionObserver) }
        compositionObserver = nil
    }

    /// A script replaced the search field's text (`setRangeText`): advance `queryRevision`, drop any owed bound value,
    /// and clear pre-close text without changing `value` (the last bound prop) so `sync()` does not overwrite the
    /// replacement and an in-flight close restores the script's text if UIKit empties the bar.
    package func scriptReplacedValue(_ replacement: String) {
        queryRevision += 1
        dropHeldValue()
        closingText = nil
        if textThroughMove != nil { textThroughMove = replacement }
        scriptText = dismissing ? replacement : nil
    }

    /// Shows an owed `value` once no close is in flight and nothing is marked; while text is still marked, the
    /// composition's end is watched. A field that has gone is owed nothing.
    private func flushOwedValue() {
        guard valueOwed, let value else { return }
        guard let field, host?.presenter.views[field.id] === field else { return dropHeldValue() }
        guard !dismissing else { return }
        if bindEditor().markedTextRange == nil, host?.presenter.fieldSelections.holdsCompositionValue(field) != true { setValue(value) }
        else { holdValueDuringComposition() }
    }

    deinit { if let compositionObserver { CFRunLoopObserverInvalidate(compositionObserver) } }

    private func beginClose(_ cause: CloseCause) {
        if let existing = pairedClose {
            // A direct close from the person or agent supersedes an unattributed cover/UIKit dismissal while leaving
            // explicit `.host` closes and prior direct closes intact
            guard cause == .cancelButton || cause == .agent,
                  existing.cause == .cover || existing.cause == .uikit else { return }
            let wasHolding = resultsHoldDetail
            pairedClose?.cause = cause
            host?.scheduleSplitProjection()
            if wasHolding && !resultsHoldDetail { swapAlongTransition() }
            return
        }
        // Capture the displayed draft. A cover or fold may have emptied the bar before UIKit reports the dismissal.
        closingText = textThroughMove ?? controller.searchBar.text ?? ""
        pairedClose = Close(presentation: presentation, queryRevision: queryRevision, boundValue: field?.props["value"] ?? "",
                            cause: cause, projection: host?.split?.searchProjectionEpoch ?? 0)
        closeDismissed = false
        dismissing = true
        presenting = false
        resignsWhenPresented = false
        host?.scheduleSplitProjection()
    }

    func closeFromAgent() {
        guard controller.isActive || open || pairedClose != nil else { return }
        beginClose(.agent)
        controller.isActive = false
    }

    func settlePairedClose(restoreBar: Bool = true) {
        // Wait until UIKit finishes presenting or dismissing (`FrameClock` retries until settled)
        guard let close = pairedClose, !controller.isBeingPresented, !controller.isBeingDismissed,
              controller.transitionCoordinator == nil else { return }
        if controller.isActive {
            // Retry an explicit close UIKit ignored while busy once the controller rests, then return so UIKit runs
            // dismissal before settlement (`FrameClock` retries until dismissal completes)
            if close.cause == .cancelButton || close.cause == .agent || close.cause == .host {
                controller.isActive = false
                host?.scheduleSplitProjection()
            }
            return
        }
        // Remove a snapshot no callback of the dismissal took
        fade(along: nil)
        pairedClose = nil
        closeDismissed = false
        dismissing = false
        let kept = (valueOwed ? value : nil) ?? closingText ?? ""
        guard let host, let field, host.presenter.views[field.id] === field, close.presentation == presentation else {
            closingText = nil
            return
        }
        // Settling ahead of an incoming user edit drops any dismissal-deferred app value so `flushOwedValue()` cannot
        // overwrite the person's edit; a write performed inside `cancelKeepsText()` itself still applies
        if !restoreBar {
            dropHeldValue()
            scriptText = nil
        }
        let userClose = isUserClose(close, in: host)
        if userClose { endDetailSession() }
        // The app's `cancel` can change the field or reopen the search; a reopening puts the close's text back itself
        // (`willPresentSearchController`).
        let keep = !userClose || cancelKeepsText()
        closingText = nil
        if !keep, !kept.isEmpty, queryRevision == close.queryRevision, presentation == close.presentation,
           !controller.isActive, self.field === field, host.presenter.views[field.id] === field,
           (field.props["value"] ?? "").utf16.elementsEqual(close.boundValue.utf16) {
            // The emptying is later than a value the app wrote over marked text before the close began
            dropHeldValue()
            field.typedText("")
            host.presenter.commitEdit(field.id, "", change: field.handlers.contains("change"))
        }
        if restoreBar, presentation == close.presentation, !controller.isActive, self.field === field, host.presenter.views[field.id] === field {
            let settledText = keep ? kept : ""
            restoreBarText(queryRevision == close.queryRevision ? settledText : nil)
            applyHiding()
        }
    }

    /// An integrated X and an automatic dismissal use the same callback. A move of the owner
    /// disqualifies that unattributed dismissal even if the fold or cover has since reversed.
    private func isUserClose(_ close: Close, in host: NavigationHost) -> Bool {
        close.cause == .agent || close.cause == .cancelButton
            || (close.cause == .uikit && host.exposesSearchOwner(self)
            && close.projection == host.split?.searchProjectionEpoch)
    }

    /// Settles a paired close that UIKit has already finished dismissing (`didDismissSearchController`) before a new
    /// edit, focus or presentation arrives ahead of the split's next projection pass. Real user events never arrive
    /// inside `syncing`, `applying`, `isServingMain`, `adapting`, or `writing`; if a programmatic UIKit callback
    /// arrives there, `drainSplitProjection` remains armed on `FrameClock` to finish settlement.
    private func settleCompletedCloseIfSafe(restoreBar: Bool = true) {
        guard closeDismissed, pairedClose != nil, !controller.isActive, !controller.isBeingPresented,
              !controller.isBeingDismissed, controller.transitionCoordinator == nil,
              let host, !host.syncing, !host.presenter.applying, !Owner.shared.isServingMain,
              let split = host.split, split.pairedSearch === self, !split.adapting, !split.writing else { return }
        settlePairedClose(restoreBar: restoreBar)
    }

    func searchBarCancelButtonClicked(_ searchBar: UISearchBar) {
        #if os(iOS)
        // UIKit 27.1 can leave a close button visible after an interrupted presentation once closed; tapping it while
        // inactive and not closing has no active search session to dismiss
        guard controller.isActive || open || pairedClose != nil else { return }
        if paired { beginClose(.cancelButton) }
        #else
        // An inactive bar has no open search session to dismiss
        guard controller.isActive else { return }
        #endif
        controller.isActive = false
    }

    private func endDetailSession() {
        guard placesResultsInDetail else { return }
        open = false
        textThroughMove = nil
        discardPostureEditing()
        if let split = host?.split, split.pairedSearch === self {
            split.searchState.resultBase = nil
            split.searchState.retainedResultBase = nil
        }
    }

    func discardPostureEditing() {
        restoreEditing = false
        savedSelection = nil
    }

    func prepareCoverMove() {
        guard placesResultsInDetail, open, pairedClose == nil, textThroughMove == nil else { return }
        textThroughMove = heldText
    }

    func preparePostureMove() {
        prepareCoverMove()
        // One move can report both a width change and a display-mode change: its first report keeps the field's state.
        guard textThroughMove != nil, !restoreEditing, savedSelection == nil, host?.split?.searchState.resultBase == nil else { return }
        // A move while the scene is in the background is UIKit laying the screen out for the system's snapshots, not a
        // fold: UIKit takes the field out of editing there and leaves it so when the app returns, as a hand-built UIKit
        // split's sidebar search does (iOS 27.1), so the field's editing is not kept for after it
        guard host?.presenter.viewport.window?.windowScene?.activationState != .background else { return }
        let editor = bindEditor()
        // UIKit can take the field out of the window, and so out of editing, before it reports the move, and gives it
        // editing back itself after the move: the range is kept either way, and Exact restores only editing it saw.
        restoreEditing = editor.isFirstResponder
        guard editor.markedTextRange == nil, let range = editor.selectedTextRange else { return }
        savedSelection = (editor.offset(from: editor.beginningOfDocument, to: range.start),
                          editor.offset(from: editor.beginningOfDocument, to: range.end))
    }

    func restoreActivationAfterPosture() {
        guard let text = textThroughMove, open, pairedClose == nil, host?.exposesSearchOwner(self) == true,
              item?.searchController === controller else { return }
        textThroughMove = nil
        let revision = queryRevision
        if !controller.isActive {
            if !restoreEditing { resignsWhenPresented = true }
            controller.isActive = true
            // Drop the request when UIKit began no move to carry it
            if !presenting { resignsWhenPresented = false }
        }
        // An action the activation ran may have written the value, and a field that edits holds what the person typed
        restoreBarText(queryRevision == revision && !bindEditor().isFirstResponder ? text : nil)
    }

    func restoreEditingAfterPosture() {
        guard restoreEditing || savedSelection != nil, textThroughMove == nil, open, pairedClose == nil, controller.isActive, !presenting,
              let host, host.exposesSearchOwner(self) else { return }
        let editor = bindEditor()
        if let other = host.presenter.keyboardEditor, other !== editor {
            discardPostureEditing()
            return
        }
        guard host.presenter.viewport.window?.isKeyWindow == true else { return }
        guard editor.window != nil, !editor.bounds.isEmpty,
              editor.isHitTestVisibleInAncestry() else {
            host.scheduleSplitProjection()
            return
        }
        guard editor.isFirstResponder else {
            // Drop the range of a field that was not editing and that the move gave no editing back
            guard restoreEditing else { return discardPostureEditing() }
            // Give UIKit's editing callbacks and any ensuing projection a turn before restoring the range.
            if editor.becomeFirstResponder() { host.scheduleSplitProjection() }
            return
        }
        let selection = savedSelection
        discardPostureEditing()
        if let selection, editor.markedTextRange == nil,
           let start = editor.position(from: editor.beginningOfDocument, offset: selection.start),
           let end = editor.position(from: editor.beginningOfDocument, offset: selection.end) {
            editor.selectedTextRange = editor.textRange(from: start, to: end)
        }
    }

    func reconcilePresentation() {
        if presenting, !controller.isBeingPresented, controller.transitionCoordinator == nil {
            // Remove a snapshot no callback of the presentation took
            fade(along: nil)
            presented(presentation)
        }
    }

    func returnAccessibilityFocus() {
        guard let host, let field else { return }
        host.presenter.afterBatch { [weak self, weak field] in
            guard let self, let field, self.field === field, let host = self.host, host.splitPrimaryExposed else { return }
            let editor = self.bindEditor()
            if editor.window != nil && !editor.isHidden {
                if !self.placesResultsInDetail { host.presenter.focus(field.id) }
                UIAccessibility.post(notification: .layoutChanged, argument: editor)
            }
        }
    }
    #endif

    /// The navigation item the controller is on.
    weak var item: UINavigationItem?
    /// The whole field does not hide while its scene is in the background with the content at rest at its top. Added
    /// when testing on iOS 27.3 on a folded iPhone Duo: the layouts the system makes there for its snapshots left a
    /// field that hides as the content scrolls at 50 of its 58 points on return, as UIKit read the bar's changing
    /// height as a scroll (a hand-built UIKit screen too). A field a scroll left partly or wholly hidden is left to
    /// UIKit, which brings it back mostly open: held, it would open whole and move the content down. Held from the
    /// scene entering the background until it is active again (`RouteController.sceneMoved`).
    var backgroundedAtTop = false {
        didSet { if backgroundedAtTop != oldValue { applyHiding() } }
    }
    #if os(iOS)
    /// Whether UIKit shows the whole field: the bar laid out as tall as it lays it out (`intrinsicContentSize`, which
    /// counts a scope bar shown). A scroll can leave the field partly hidden with the content still at rest at its top,
    /// UIKit shrinking the content's inset with it. A bar not laid out yet is left to UIKit, and one that reports no
    /// height of its own is taken as whole.
    var showsWholeField: Bool {
        guard let bar = item?.searchController?.searchBar, bar.bounds.width > 0 else { return false }
        let whole = bar.intrinsicContentSize.height
        return whole == UIView.noIntrinsicMetric || bar.frame.height >= whole - 0.5
    }
    #endif
    /// The field scrolls away with the content only while it is empty
    /// (`NavigationHost.searchField`), and never when its author made it
    /// stick vertically, CSS's way to keep a box in view as its scroller
    /// scrolls (React Navigation's `hideWhenScrolling={false}`): `position:
    /// sticky` with a `top` or `bottom` that is not `auto` (CSS Positioned
    /// Layout 3 §3.4: a box with both `auto` does not stick on that axis).
    @discardableResult
    func applyHiding() -> Bool {
        #if os(iOS)
        guard let item, item.searchController === controller else { return false }
        let sticks = field.map { f in
            f.layoutPosition == "sticky" && ["top", "bottom"].contains { f.style[$0]?.length(basis: 0) != nil }
        } ?? false
        let closing = closeEmpties ? "" : closingText
        let text = (valueOwed ? value : nil) ?? closing ?? controller.searchBar.text ?? ""
        let hides = text.isEmpty && !sticks && !backgroundedAtTop
        if item.hidesSearchBarWhenScrolling != hides {
            item.hidesSearchBarWhenScrolling = hides
            return true
        }
        #endif
        return false
    }
    func willPresentSearchController(_ search: UISearchController) {
        #if os(iOS)
        bindEditor()
        if paired { settleCompletedCloseIfSafe() }
        // A close this reopening supersedes does not put its text back itself
        let kept = closeEmpties ? nil : closingText
        #endif
        // Reopening supersedes an older dismissal, whose end UIKit may not report
        emptyingCloseRevision = nil
        dismissing = false
        closingItself = false
        closingText = nil
        presenting = true
        presentation &+= 1
        #if os(iOS)
        pairedClose = nil
        closeDismissed = false
        if placesResultsInDetail { open = true }
        restoreBarText(kept)
        if paired {
            if !placesResultsInDetail || host?.split?.searchState.resultBase == nil && host?.split?.searchState.ownerMoving != true {
                host?.searchInteracted(self)
            }
            results?.update(self)
            host?.scheduleSplitProjection()
            swapAlongTransition()
        }
        #endif
    }
    #if os(iOS)
    /// The results come into the detail column, or give it back, as the delegate announces the search's move, under a
    /// snapshot that fades out on the move's own coordinator (`fade(along:)`), or goes as the move ends without one
    /// (LLP 1127.000 D2).
    private func swapAlongTransition() {
        fading?.removeFromSuperview()
        fading = nil
        guard placesResultsInDetail, let split = host?.split, split.pairedSearch === self else { return }
        fading = split.swapResultsWithSearch()
    }

    /// Fades the snapshot over the swap out alongside the search's move, as UIKit begins it and an animation can still
    /// join it (`SearchControllerIOS`)
    private func fade(along transition: UIViewControllerTransitionCoordinator?) {
        guard let cover = fading else { return }
        fading = nil
        guard let split = host?.split else { return cover.removeFromSuperview() }
        split.fadeOut(cover, along: transition)
    }
    #endif
    func didPresentSearchController(_ search: UISearchController) {
        #if os(iOS)
        bindEditor()
        showScopes()
        fade(along: nil)
        #endif
        // Inside UIKit's completion of the move its refocus may still come: what the host held back goes after it
        let move = presentation
        let finish = { [weak self] in
            guard let self, move == presentation else { return }
            #if os(iOS)
            // Swap N1 once presentation releases its coordinator if a close began during presentation
            if paired, dismissing, !resultsHoldDetail { swapAlongTransition() }
            #endif
            presented(move)
        }
        if search.transitionCoordinator == nil { finish() } else { DispatchQueue.main.async(execute: finish) }
    }
    /// UIKit is moving the bar into search: from `willPresentSearchController` until the turn after
    /// `didPresentSearchController`. The host starts nothing then that ends the field's editing or covers its route
    /// (`resign`, `NavigationHost.searchCovered`), as it starts no push while another runs.
    package private(set) var presenting = false
    /// An end of editing asked for while UIKit moved the bar into search.
    private var resignsWhenPresented = false
    /// Which move into search `presenting` is for: a late end of an earlier one does not end a later one's hold.
    private var presentation = 0
    private func presented(_ move: Int) {
        guard presenting, move == presentation else { return }
        presenting = false
        if resignsWhenPresented {
            resignsWhenPresented = false
            editor.resignFirstResponder()
        }
        #if os(iOS)
        bindEditor()
        if paired { host?.scheduleSplitProjection() }
        else { host?.searchPresented() }
        #else
        host?.searchPresented()
        #endif
        settle()
    }
    /// Exact's own end of the field's editing: the app's `blur()`, and the host's before UIKit covers the field's
    /// route. UIKit can restore first responder at the end of its presentation,
    /// so an end asked for during that move waits for the move to end.
    /// UIKit's own end during the move (iOS 27.1: its floating bar takes the field from one view to another) is
    /// followed by that refocus after a person's tap, which keeps the field the person's.
    package func resign() {
        #if os(iOS)
        discardPostureEditing()
        #endif
        if presenting { resignsWhenPresented = true; return }
        editor.resignFirstResponder()
    }
    /// A focus asked for after an end of editing that waits for the move into search: the field stays the person's.
    package func keepEditing() { resignsWhenPresented = false }
    /// The host's own close: the field's route leaves or no longer holds the field, or the split reveals its list over
    /// the results. The text stays.
    func close() {
        #if os(iOS)
        if paired {
            let closes = controller.isActive || open
            // The close takes the text kept through a cover or a fold before the session's end drops it
            if closes { beginClose(.host) }
            endDetailSession()
            if closes { controller.isActive = false }
            return
        }
        #endif
        guard controller.isActive else { return }
        closingItself = true
        controller.isActive = false
    }
    func willDismissSearchController(_ search: UISearchController) {
        #if os(iOS)
        if paired {
            let exposed = host?.mayCancelSearch(self) == true
            if !exposed { prepareCoverMove() }
            beginClose(exposed ? .uikit : .cover)
            swapAlongTransition()
            return
        }
        #endif
        dismissing = true
        if presenting {
            // A close that interrupts the move into search: nothing waits for that move any more
            presenting = false
            resignsWhenPresented = false
            DispatchQueue.main.async { [weak self] in self?.host?.searchPresented() }
        }
        closingText = search.searchBar.text
        // The person's close is HTML's `cancel` at the field; its action's `preventDefault()` keeps the text, as a
        // dialog's keeps it open. Otherwise the close takes UIKit's emptying, the platform's default. A host's own
        // close, a route going and a sheet moving keep the text.
        let persons = !closingItself && editingCompletion == nil && host?.changing == false && host?.presenter.modalHost.inTransition == false
        // Read the revision before `cancel` runs: a value write or script replacement inside it, or later in the close,
        // supersedes the emptying
        let revision = queryRevision
        emptyingCloseRevision = persons && !cancelKeepsText() ? revision : nil
        #if os(iOS)
        if closeEmpties { dropHeldValue() }
        #endif
        // The keyboard leaves as the search begins to close, as SwiftUI's `searchable` takes it: closed by its close
        // button, UIKit's integrated bar keeps its field the first responder until the field's view goes at the
        // dismissal's end (iOS 27.1), the keyboard meanwhile showing capitals for the emptied field
        editor.resignFirstResponder()
    }
    func didDismissSearchController(_ search: UISearchController) {
        #if os(iOS)
        bindEditor()
        fade(along: nil)
        if paired {
            if pairedClose != nil, !controller.isActive { closeDismissed = true }
            host?.scheduleSplitProjection()
            return
        }
        #endif
        dismissing = false
        let empties = closeEmpties
        emptyingCloseRevision = nil
        closingItself = false
        let kept = closingText
        closingText = nil
        if empties {
            let text = search.searchBar.text ?? ""
            searchBar(search.searchBar, textDidChange: text)
            if let field, let presenter = host?.presenter, presenter.views[field.id] === field {
                // Close also commits its reset when the Search key or a drag already ended editing
                presenter.commitEdit(field.id, text, change: field.handlers.contains("change"))
            }
        }
        #if os(iOS)
        restoreBarText(empties ? nil : kept)
        #else
        if !empties, let field, let value = field.props["value"] ?? kept, search.searchBar.text != value {
            // The field keeps its value; UIKit emptied its bar. Written once the search is closed, so the bar stays
            // closed, holding the text, and shows it again when the person opens it.
            search.searchBar.text = value
            self.value = value
        }
        #endif
        applyHiding()
        #if os(iOS)
        showScopes()
        #endif
    }
    /// HTML's `cancel` at the field for the person's close; whether its action called `preventDefault()`.
    private func cancelKeepsText() -> Bool {
        guard let field, field.handlers.contains("cancel"), let presenter = host?.presenter,
              presenter.views[field.id] === field else { return false }
        return presenter.searchCancelPreventsReset(field.id)
    }
    func searchBar(_ bar: UISearchBar, textDidChange text: String) {
        #if os(iOS)
        if paired { settleCompletedCloseIfSafe(restoreBar: false) }
        #endif
        guard let field, let presenter = host?.presenter, presenter.views[field.id] === field else { return }
        #if os(iOS)
        if paired {
            // Dismissal resets belong to `pairedClose`, and move-time bar resets while `ownerMoving` are not the
            // person's edits
            guard pairedClose == nil, host?.split?.searchState.ownerMoving != true else { return }
            queryRevision += 1
            scriptText = nil
            if textThroughMove != nil { textThroughMove = text }
            if controller.isActive || open { host?.searchInteracted(self, editing: true) }
        } else if !dismissing {
            scriptText = nil
        }
        #endif
        #if os(iOS)
        let marked = bindEditor().markedTextRange != nil
        #else
        let marked = false
        #endif
        if field.hearsComposition, marked, !presenter.fieldSelections.isComposing(field) {
            guard presenter.fieldSelections.beginComposition(field, value: field.toldText ?? field.props["value"] ?? "") else {
                #if os(iOS)
                bindEditor().unmarkText()
                #endif
                return
            }
        }
        field.typedText(text)
        if !marked { presenter.fieldSelections.finishComposition(field, value: text) }
        #if os(iOS)
        flushOwedValue()
        applyClosedHiding()
        #endif
        field.applyFieldDirection() // a `direction` that came while it composed (LLP 1001 §1)
    }
    func textField(_ textField: UITextField, shouldChangeCharactersIn range: NSRange, replacementString string: String) -> Bool {
        guard field?.textField(textField, shouldChangeCharactersIn: range, replacementString: string) ?? true else { return false }
        return textDelegate?.textField?(textField, shouldChangeCharactersIn: range, replacementString: string) ?? true
    }
    /// Paired search holds its projection until the closing presentation is
    /// inactive and its transition has settled. Ordinary search follows UIKit's dismissal callbacks.
    private(set) var dismissing = false
    /// The view that edits: the bar's text field (tvOS's bar edits itself).
    var editor: UIResponder {
        #if os(tvOS)
        controller.searchBar
        #else
        controller.searchBar.searchTextField
        #endif
    }
    /// Reads the search again once a move settles: the field UIKit shows and the paired results. An open search stays
    /// open as its editing ends, with text or without, as UIKit leaves a hand-built one.
    func settle() {
        #if os(iOS)
        bindEditor()
        if paired { results?.update(self) }
        #endif
    }
    func textFieldShouldClear(_ textField: UITextField) -> Bool {
        guard field?.textFieldShouldClear(textField) ?? true else { return false }
        return textDelegate?.textFieldShouldClear?(textField) ?? true
    }
    func textFieldDidChangeSelection(_ textField: UITextField) {
        textDelegate?.textFieldDidChangeSelection?(textField)
        if let field {
            if textField.markedTextRange == nil { field.finishSilentUnmark(text: textField.text ?? "") }
            host?.presenter.fieldSelections.changed(field)
        }
        field?.applyFieldDirection() // a `direction` that came while it composed (LLP 1001 §1)
    }
    // UISearchBar remains the recipient of UIKit's focus and return callbacks. It is the field's own
    // delegate in the search controller this object holds, so it lives as long as this object, and UIKit's own
    // class answers the same at each call: unlike an app's delegate (`ForwardingDelegate`), it needs no strong hold
    // and no unconditional forwarding.
    override func responds(to selector: Selector!) -> Bool {
        super.responds(to: selector) || (textDelegate?.responds(to: selector) ?? false)
    }
    override func forwardingTarget(for selector: Selector!) -> Any? {
        textDelegate?.responds(to: selector) == true ? textDelegate : nil
    }
    func searchBarTextDidBeginEditing(_ bar: UISearchBar) {
        #if os(iOS)
        bindEditor()
        if paired { settleCompletedCloseIfSafe() }
        #endif
        // UIKit begins the field's editing again while a close it began goes on, after the close took the keys away
        // (`willDismissSearchController`): no focus of the person's, so the app hears none and the keys go again
        if dismissing {
            if !paired { editor.resignFirstResponder() }
            return
        }
        guard let field else { return }
        #if os(iOS)
        if paired { host?.searchInteracted(self, editing: true) }
        #endif
        host?.presenter.fieldSelections.focused(field)
        host?.presenter.focus(field.id)
    }
    /// The keyboard's Search key is this field's Return (LLP 1115.000 D9.2):
    /// its `submit`, then the keyboard goes away, as a hand-built search
    /// bar's delegate resigns it, and the search stays as typed.
    func searchBarSearchButtonClicked(_ bar: UISearchBar) {
        if let field, let presenter = host?.presenter, presenter.views[field.id] === field {
            if presenter.fieldSelections.isComposing(field) {
                #if os(iOS)
                if bindEditor().markedTextRange != nil { bindEditor().unmarkText() }
                #endif
                presenter.fieldSelections.finishComposition(field, value: bar.text ?? "")
                #if os(iOS)
                flushOwedValue()
                #endif
            }
            presenter.commitEdit(field.id, bar.text ?? "", change: field.handlers.contains("change"))
            if field.handlers.contains("submit") { presenter.submit(field.id) }
        }
        resign()
    }
    func searchBarTextDidEndEditing(_ bar: UISearchBar) {
        if controller.transitionCoordinator == nil { DispatchQueue.main.async { [weak self] in self?.settle() } }
        let completion = editingCompletion
        editingCompletion = nil
        if let field, let presenter = host?.presenter, presenter.views[field.id] === field {
            // UIKit may have emptied the bar by the time a close ends editing: a close that keeps the text commits the
            // text it had, and one that takes the emptying tells the app the emptied field and commits it, `input`
            // before `change`, which leaves the dismissal's end nothing new to tell. A paired close commits its text
            // here, and its emptying once the app's `cancel` has answered (`settlePairedClose`).
            #if os(iOS)
            // A value the app wrote or a script replaced since the close began is the field's text
            let kept = valueOwed ? self.value : (scriptText ?? closingText)
            let movingValue = host?.split?.searchState.ownerMoving == true ? textThroughMove : nil
            #else
            let kept = closingText
            let movingValue: String? = nil
            #endif
            let closingValue = closeEmpties ? "" : kept
            let value = completion?.value ?? (dismissing ? closingValue : movingValue ?? bar.text) ?? ""
            if completion == nil, dismissing, closeEmpties { searchBar(bar, textDidChange: value) }
            presenter.fieldSelections.endCompositionBeforeBlur(field, value: value)
            #if os(iOS)
            if !dismissing { flushOwedValue() }
            let committed = !dismissing ? (bar.text ?? value) : value
            #else
            let committed = value
            #endif
            presenter.commitEdit(field.id, committed, change: field.handlers.contains("change"))
            presenter.blur(field.id)
        }
        if let completion { host?.presenter.afterBatch(completion.finish) }
    }

    /// Keep the authored field alive until UIKit delivers its final edit and blur.
    func endEditing(completion: @escaping () -> Void) -> Bool {
        guard let field, let presenter = host?.presenter, presenter.views[field.id] === field,
              let editor = field.headerField, editor.isEditing else { return false }
        if editingCompletion == nil {
            editingCompletion = (editor.text ?? "", completion)
            close()
            // The field that edits, which on the folded iPhone Duo is out of the search bar's views
            editor.endEditing(true)
        }
        return true
    }
}

#if os(iOS)
extension HeaderSearch: BarSearch {
    package func flushHeldValue() { flushOwedValue() }
}

extension HeaderSearch: UISearchResultsUpdating {
    func updateSearchResults(for search: UISearchController) {
        bindEditor()
        if let results {
            defer { results.update(self) }
            guard search.isBeingDismissed, field?.handlers.contains("cancel") == true,
                  let text = closingText, !text.isEmpty, search.searchBar.text?.isEmpty != false,
                  textThroughMove == nil, let close = pairedClose, let host, isUserClose(close, in: host) else { return }
            // UIKit needs its reset to collapse an integrated button's field back into the button
            if #available(iOS 26.0, *), search.searchBarPlacement == .integratedButton { return }
            writeBarText(text)
        } else if closeEmpties {
            // UIKit resets the query without the bar's text-change callback
            searchBar(search.searchBar, textDidChange: search.searchBar.text ?? "")
        }
    }
}

/// UIKit's search controller, which tells its owner as UIKit begins to present or dismiss it, with the move's
/// coordinator, while an animation can still be queued in its context: the delegate's `willPresentSearchController(_:)`
/// and `willDismissSearchController(_:)` come before UIKit names the coordinator, and a turn later
/// `animateAlongsideTransition(in:animation:completion:)` returns false.
final class SearchControllerIOS: UISearchController {
    var willMove: ((UIViewControllerTransitionCoordinator?) -> Void)?

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        willMove?(transitionCoordinator)
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        willMove?(transitionCoordinator)
    }
}
#endif
#endif
