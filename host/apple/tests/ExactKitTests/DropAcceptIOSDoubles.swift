#if os(iOS)
import UIKit
import UniformTypeIdentifiers

final class MockSpringContext: NSObject, UISpringLoadedInteractionContext {
    let point: CGPoint
    init(point: CGPoint) { self.point = point }
    var state: UISpringLoadedInteractionEffectState = .inactive
    var targetView: UIView?
    var targetItem: Any?
    func location(in view: UIView?) -> CGPoint { view.map { $0.convert(point, from: nil) } ?? point }
}

final class QuietDropDelegate: NSObject, UIDropInteractionDelegate {}

final class MockTextDropRequest: NSObject, UITextDropRequest {
    let dropSession: UIDropSession
    init(_ session: UIDropSession) { dropSession = session }
    var dropPosition: UITextPosition { UITextPosition() }
    var suggestedProposal: UITextDropProposal { UITextDropProposal(operation: .copy) }
    var isSameView: Bool { false }
}

final class MockDropSession: NSObject, UIDropSession {
    private let stored: [UIDragItem]
    var reads = 0; var point: CGPoint; var local: UIDragSession?
    var items: [UIDragItem] { reads += 1; return stored }
    init(_ providers: [NSItemProvider], at point: CGPoint, local: UIDragSession? = nil) {
        self.stored = providers.map(UIDragItem.init(itemProvider:)); self.point = point; self.local = local
    }
    func location(in view: UIView) -> CGPoint { view.convert(point, from: nil) }
    var allowsMoveOperation: Bool { false }
    var isRestrictedToDraggingApplication: Bool { false }
    func hasItemsConforming(toTypeIdentifiers typeIdentifiers: [String]) -> Bool { false }
    func canLoadObjects(ofClass aClass: any NSItemProviderReading.Type) -> Bool { false }
    var localDragSession: (any UIDragSession)? { local }
    var progressIndicatorStyle: UIDropSessionProgressIndicatorStyle = .none
    func loadObjects(ofClass aClass: any NSItemProviderReading.Type, completion: @escaping ([any NSItemProviderReading]) -> Void) -> Progress { Progress() }
    let progress = Progress()
}

/// A provider of one representation whose loads the test answers: it records each `loadDataRepresentation`
/// as it is asked, tells `onRequest`, and keeps its completion until `answer`
final class HeldProvider: NSItemProvider {
    private let data: Data
    private(set) var requested = false
    var onRequest: (() -> Void)?
    private var pending: [(Data?, (any Error)?) -> Void] = []
    init(_ typeIdentifier: String, _ data: String) {
        self.data = Data(data.utf8); super.init()
        registerDataRepresentation(forTypeIdentifier: typeIdentifier, visibility: .all) { _ in nil }
    }
    override func loadDataRepresentation(forTypeIdentifier typeIdentifier: String, completionHandler: @escaping (Data?, (any Error)?) -> Void) -> Progress {
        requested = true
        onRequest?()
        pending.append(completionHandler)
        return Progress(totalUnitCount: 1)
    }
    /// Answers the loads asked so far
    func answer() {
        let calls = pending
        pending = []
        for call in calls { call(data, nil) }
    }
}

final class MismatchedFileProvider: NSItemProvider {
    private let returnedURL: URL
    init(advertised: UTType, returns url: URL) {
        self.returnedURL = url; super.init()
        registerFileRepresentation(forTypeIdentifier: advertised.identifier, fileOptions: [], visibility: .all) { done in done(url, false, nil); return nil }
    }
    override func loadFileRepresentation(forTypeIdentifier typeIdentifier: String, completionHandler: @escaping (URL?, (any Error)?) -> Void) -> Progress {
        DispatchQueue.global().async { [returnedURL] in completionHandler(returnedURL, nil) }
        return Progress(totalUnitCount: 1)
    }
}

final class MockLocalDragSession: NSObject, UIDragSession {
    var items: [UIDragItem] = []; var localContext: Any?
    func location(in view: UIView) -> CGPoint { .zero }
    var allowsMoveOperation: Bool { false }
    var isRestrictedToDraggingApplication: Bool { false }
    func hasItemsConforming(toTypeIdentifiers typeIdentifiers: [String]) -> Bool { false }
    func canLoadObjects(ofClass aClass: any NSItemProviderReading.Type) -> Bool { false }
}
#endif
