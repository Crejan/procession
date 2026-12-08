/// Text a daemon has already escaped by the rule of `Outside` (preserve's names, paths, hosts and tags). `raw` is what
/// came and what goes back in a request: escaping it again would double each backslash and name another file.
public struct Escaped: Hashable, Sendable {
    public let raw: String

    public init(_ raw: String) { self.raw = raw }

    /// The text as it came. One that still holds a character the rule escapes is a fault of the daemon: that one is
    /// escaped here, so that the character never takes effect on the screen.
    public var shown: String {
        raw.unicodeScalars.contains { $0 != "\\" && Outside.isRefused($0) } ? Outside.escape(raw) : raw
    }
}
