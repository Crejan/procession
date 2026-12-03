/// Stands in for the check of a connection's audit token: whether the peer passes is what a test says.
final class FakeCaller: CallerCheck {
    private let why: String?
    private(set) var asked = 0

    init(refusing why: String? = nil) {
        self.why = why
    }

    func refusal(_ connection: Int32) -> String? {
        asked += 1
        return why
    }
}
