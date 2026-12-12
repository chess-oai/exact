// Wire payloads for pointer and press events (`runner/src/runner/pointer.rs`).

/// The pointer's four events and their ABI kinds (LLP 1005 §3).
package enum PointerKind: UInt32 { case down = 29, up = 30, move = 31, cancel = 65 }

/// A press's click count and pointing device (`MouseEvent.detail`, `MouseEvent.pointerType`).
package struct PressInput: Equatable {
    package static let neutral = PressInput(detail: 0, pointerType: "")
    package var detail: Int, pointerType: String
    package init(detail: Int, pointerType: String) {
        precondition(detail >= 0, "MouseEvent.detail must be nonnegative")
        precondition(["", "mouse", "pen", "touch"].contains(pointerType), "invalid MouseEvent.pointerType: \(pointerType)")
        self.detail = detail; self.pointerType = pointerType
    }
}

/// DOM's `PointerEvent` subset carried to the runner (LLP 1056 §3 stage 3, LLP 1094 D11).
package struct PointerSample {
    package var x: Double, y: Double, buttons: Int, pressure: Double, type: String, id: Int
    package var clientX: Double, clientY: Double
    /// Modifiers held (`KeyCodes.held`), DOM button (-1 on move and buttonless `contextmenu`), and window-primary status (false on `contextmenu`).
    package var held = "", button = 0, isPrimary = true
    package var line: String { line(primary: isPrimary) }
    package func line(primary: Bool) -> String {
        "\(x),\(y),\(button),\(buttons),\(min(1, max(0, pressure))),\(type),\(id),\(clientX),\(clientY),\(held),\(primary)"
    }
    package init(x: Double, y: Double, buttons: Int, pressure: Double, type: String, id: Int, clientX: Double, clientY: Double,
                 held: String = "", button: Int = 0, isPrimary: Bool = true) {
        self.x = x; self.y = y; self.buttons = buttons; self.pressure = pressure; self.type = type; self.id = id
        self.clientX = clientX; self.clientY = clientY; self.held = held; self.button = button; self.isPrimary = isPrimary
    }
}
