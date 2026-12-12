// UIKit removes a destroyed view in the turn its batch applies, so no view
// waits to be taken down, as one does on the Mac (`Mac/RetireMac.swift`).
#if os(iOS) || os(tvOS)
import UIKit

extension Presenter {
    func finishTeardown() {}
}

extension NodeView {
    var held: Bool { false }
}
#endif
