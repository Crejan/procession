import Foundation

/// The types of RFC 4251, section 5, as the holder protocol uses them.
enum Wire {
    static func u8(_ v: UInt8) -> Data { Data([v]) }

    static func u32(_ v: UInt32) -> Data {
        var n = v.bigEndian
        return Data(bytes: &n, count: 4)
    }

    static func i64(_ v: Int64) -> Data {
        var n = v.bigEndian
        return Data(bytes: &n, count: 8)
    }

    static func string(_ bytes: Data) -> Data {
        u32(UInt32(bytes.count)) + bytes
    }

    static func string(_ s: String) -> Data {
        string(Data(s.utf8))
    }

    /// Two's complement: a zero byte in front where the top bit is set, so that the number stays positive.
    static func mpint(_ raw: Data) -> Data {
        // A slice's indices do not start at 0.
        guard let firstSignificant = raw.firstIndex(where: { $0 != 0 }) else {
            return u32(0)
        }
        var v = Data(raw[firstSignificant...])
        if (v[v.startIndex] & 0x80) != 0 {
            v.insert(0, at: v.startIndex)
        }
        return string(v)
    }

    struct Reader {
        let data: Data
        private var offset = 0
        var remaining: Int { data.count - offset }

        init(_ data: Data) { self.data = data }

        private mutating func take(_ count: Int) -> Data? {
            guard count >= 0, remaining >= count else { return nil }
            let start = data.startIndex + offset
            offset += count
            return Data(data[start..<(start + count)])
        }

        mutating func u8() -> UInt8? { take(1)?.first }

        mutating func u32() -> UInt32? {
            take(4)?.reduce(0) { ($0 << 8) | UInt32($1) }
        }

        mutating func i64() -> Int64? {
            take(8).map { bytes in Int64(bitPattern: bytes.reduce(0) { ($0 << 8) | UInt64($1) }) }
        }

        mutating func string() -> Data? {
            guard let length = u32() else { return nil }
            return take(Int(length))
        }

        mutating func text() -> String? { string().flatMap(Wire.text) }
    }

    /// The text in UTF-8 `bytes`; nil if they are not UTF-8.
    static func text(_ bytes: Data) -> String? {
        // Decoding puts U+FFFD for what is not UTF-8, so only true UTF-8 comes back as the same bytes.
        let text = String(decoding: bytes, as: UTF8.self)
        return text.utf8.elementsEqual(bytes) ? text : nil
    }
}
