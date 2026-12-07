import Foundation

/// A string that came from outside: a program's name, a service's, what the record holds. It is no `String`, so that a
/// view cannot show it as it is by mistake: it shows `shown`, and `raw` only goes back to the daemon that sent it.
public struct Outside: Hashable, Sendable {
    public let raw: String

    public init(_ raw: String) { self.raw = raw }

    public var shown: String { Outside.escape(raw) }

    /// The workspace's rule, the form of `p_ermit::text::escape`: every control character, bidirectional mark and line
    /// or paragraph separator is visible text (`\u{202e}`), and a backslash is doubled.
    public static func escape(_ text: String) -> String {
        var out = String.UnicodeScalarView()
        for scalar in text.unicodeScalars {
            if scalar == "\\" {
                out.append(contentsOf: "\\\\".unicodeScalars)
            } else if isRefused(scalar) {
                out.append(contentsOf: "\\u{\(String(scalar.value, radix: 16))}".unicodeScalars)
            } else {
                out.append(scalar)
            }
        }
        return String(out)
    }

    private static func isRefused(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.value {
        case 0x00...0x1F, 0x7F...0x9F: return true
        case 0x061C, 0x200E, 0x200F, 0x202A...0x202E, 0x2066...0x2069: return true
        case 0x2028, 0x2029: return true
        default: return false
        }
    }
}
