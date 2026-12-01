// The prompt's words: ../../doc/holder-protocol.md, section 6.

enum Words {
    /// The most words handed in, in Unicode scalar values.
    static let most = 259

    static let check = "pledge (confirm):"

    /// The fixed words of a key's prompt; nil for a purpose whose key shows none.
    static func fixed(_ purpose: Purpose) -> String? {
        switch purpose {
        case .shared: return "pledge (shared key):"
        case .confirmed: return "pledge (approval):"
        case .delegation: return "pledge (delegation):"
        case .notKept, .bound, .automatic, .connection: return nil
        }
    }

    /// Whether `words` may be handed in. What does not fit is refused, never cut.
    static func fit(_ words: String) -> Bool {
        (1...most).contains(words.unicodeScalars.count)
            && !words.unicodeScalars.contains { $0.value < 0x20 || (0x7f...0x9f).contains($0.value) }
    }

    static func prompt(_ fixed: String, _ words: String) -> String { fixed + " " + words }
}
