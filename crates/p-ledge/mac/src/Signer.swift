// What makes keys and signs with them, behind a protocol: real/ has the Secure Enclave, fake/ what stands in for it.
// Nothing here or behind it keeps a context or a key beyond the call that made it: tests/SourceTests.swift.

import Foundation

/// One authentication context, for one prompt.
protocol PresenceContext: AnyObject {
    /// Closes the prompt it shows and makes the context useless. May come twice.
    func invalidate()
    /// Asks the Mac's owner with `prompt` and waits for the answer; nil is the person's yes.
    func authenticateOwner(_ prompt: String) -> SystemError?
}

/// A key's handle: whoever has it can sign. The holder's own secret is kept the same way. Never printed; wiped, as
/// far as Data allows it, when it is let go.
final class Handle: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    private(set) var bytes: Data

    init(_ bytes: Data) { self.bytes = bytes }

    deinit { bytes.resetBytes(in: bytes.startIndex..<bytes.endIndex) }

    var description: String { "(a key handle)" }
    var debugDescription: String { description }
    var customMirror: Mirror { Mirror(self, children: []) }
}

protocol Signer: AnyObject {
    associatedtype Context: PresenceContext

    /// A context nobody has used, whose prompt says `prompt` when a key signs with it.
    func freshContext(_ prompt: String) -> Context

    /// A new P-256 key: its handle and its public point (65 bytes). Asks nobody.
    func makeKey(_ protection: Protection) -> Result<(handle: Handle, point: Data), SystemError>

    /// r and s (64 bytes) over the SHA-256 of `data` by the key of `handle`, which must be the key of `point`. A key
    /// with presence asks with the prompt of `context`; a key without takes none.
    func sign(_ data: Data, _ handle: Handle, point: Data, context: Context?) -> Result<Data, SystemError>
}

enum SSHKey {
    static let type = "ecdsa-sha2-nistp256"
    private static let curve = "nistp256"

    /// RFC 5656, section 3.1; `point` is 0x04, X, Y.
    static func blob(point: Data) -> Data {
        Wire.string(type) + Wire.string(curve) + Wire.string(point)
    }

    /// The point in a public blob; nil if it is none of a key this holder makes.
    static func point(of blob: Data) -> Data? {
        var reader = Wire.Reader(blob)
        guard let type = reader.text(), type == Self.type, let curve = reader.text(), curve == Self.curve,
            let point = reader.string(), point.count == 65, reader.remaining == 0
        else { return nil }
        return point
    }

    /// RFC 5656, section 3.1.2; nil if `raw` is not r and s.
    static func signature(raw: Data) -> Data? {
        guard raw.count == 64 else { return nil }
        let body = Wire.mpint(raw.prefix(32)) + Wire.mpint(raw.suffix(32))
        return Wire.string(type) + Wire.string(body)
    }
}
