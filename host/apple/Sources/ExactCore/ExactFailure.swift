/// A refusal whose description is the whole of what a caller reports: a
/// session that would not boot or answer, an unavailable App Group, an arm
/// that would not load.
public struct ExactFailure: Error, CustomStringConvertible {
    public let description: String
    /// Whether the runtime or owner refused the call as busy rather than failing a turn.
    public let busy: Bool
    public init(description: String, busy: Bool = false) {
        self.description = description
        self.busy = busy
    }
}
