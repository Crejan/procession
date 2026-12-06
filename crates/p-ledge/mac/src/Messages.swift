// The messages between pledge and its key holder, byte for byte: ../../doc/holder-protocol.md, sections 3 to 5.

import Foundation

enum HolderProtocol {
    static let version: UInt32 = 1
    /// The longest message, without its length.
    static let maxMessage = 262_144

    /// `message` as it crosses the pipe.
    static func frame(_ message: Data) -> Data {
        precondition((1...maxMessage).contains(message.count), "a message outside the limit")
        return Wire.string(message)
    }

    /// The message in `frame`; nil unless the bytes are exactly one frame.
    static func message(frame: Data) -> Data? {
        var reader = Wire.Reader(frame)
        guard let message = reader.string(), reader.remaining == 0, (1...maxMessage).contains(message.count) else {
            return nil
        }
        return message
    }
}

enum Protection: UInt8 {
    case none = 0
    case presence = 1
}

enum Purpose: UInt8, CaseIterable {
    /// Listed only by a holder that asks nothing; never made.
    case notKept = 0
    case bound = 1
    case shared = 2
    case confirmed = 3
    case automatic = 4
    case delegation = 5
    case connection = 6

    var fitting: Protection {
        switch self {
        case .shared, .confirmed, .delegation: return .presence
        case .notKept, .bound, .automatic, .connection: return .none
        }
    }
}

enum Request: Equatable {
    case version(UInt32)
    case list
    case create(keyType: String, meta: Data, protection: Protection, purpose: Purpose)
    case sign(blob: Data, data: Data, words: String, timeout: UInt32)
    case check(words: String, timeout: UInt32)
    case retire(blob: Data, words: String, timeout: UInt32)
    case stop

    private enum Op {
        static let list: UInt8 = 1
        static let sign: UInt8 = 2
        static let create: UInt8 = 3
        static let retire: UInt8 = 4
        static let version: UInt8 = 5
        static let check: UInt8 = 6
        static let stop: UInt8 = 7
    }

    /// The request in `message` (type and payload); nil if it is not one, to the byte.
    init?(message: Data) {
        var reader = Wire.Reader(message)
        guard let op = reader.u8(), let request = Request.read(op, &reader), reader.remaining == 0 else { return nil }
        self = request
    }

    private static func read(_ op: UInt8, _ reader: inout Wire.Reader) -> Request? {
        switch op {
        case Op.version:
            return reader.u32().map(Request.version)
        case Op.list:
            return .list
        case Op.create:
            guard let keyType = reader.text(), let meta = reader.string(),
                let protection = reader.u8().flatMap(Protection.init(rawValue:)),
                let purpose = reader.u8().flatMap(Purpose.init(rawValue:)), purpose != .notKept
            else { return nil }
            return .create(keyType: keyType, meta: meta, protection: protection, purpose: purpose)
        case Op.sign:
            guard let blob = reader.string(), let data = reader.string(), let words = reader.text(),
                let timeout = readTimeout(&reader)
            else { return nil }
            return .sign(blob: blob, data: data, words: words, timeout: timeout)
        case Op.check:
            guard let words = reader.text(), let timeout = readTimeout(&reader) else { return nil }
            return .check(words: words, timeout: timeout)
        case Op.retire:
            guard let blob = reader.string(), let words = reader.text(), let timeout = readTimeout(&reader)
            else { return nil }
            return .retire(blob: blob, words: words, timeout: timeout)
        case Op.stop:
            return .stop
        default:
            return nil
        }
    }

    private static func readTimeout(_ reader: inout Wire.Reader) -> UInt32? {
        reader.u32().flatMap { $0 == 0 ? nil : $0 }
    }

    var message: Data {
        switch self {
        case .version(let version):
            return Wire.u8(Op.version) + Wire.u32(version)
        case .list:
            return Wire.u8(Op.list)
        case .create(let keyType, let meta, let protection, let purpose):
            return Wire.u8(Op.create) + Wire.string(keyType) + Wire.string(meta)
                + Data([protection.rawValue, purpose.rawValue])
        case .sign(let blob, let data, let words, let timeout):
            return Wire.u8(Op.sign) + Wire.string(blob) + Wire.string(data) + Wire.string(words) + Wire.u32(timeout)
        case .check(let words, let timeout):
            return Wire.u8(Op.check) + Wire.string(words) + Wire.u32(timeout)
        case .retire(let blob, let words, let timeout):
            return Wire.u8(Op.retire) + Wire.string(blob) + Wire.string(words) + Wire.u32(timeout)
        case .stop:
            return Wire.u8(Op.stop)
        }
    }
}

/// Why the holder ended a prompt itself.
enum Closing: UInt8 {
    case deadline = 1
    case stop = 2
}

enum FailReason: UInt8 {
    case notRecognised = 1
    case words = 2
    case system = 3
}

/// How a sign, check or retire that was carried out ended.
enum Ending: Equatable {
    /// With the signature blob, for a sign.
    case done(Data?)
    case declined
    case closed(Closing)
    case cannotAskNow
    case failed(FailReason, domain: String, code: Int64, text: String)
    case keyEnded

    static let words = Ending.failed(.words, domain: "", code: 0, text: "")

    var body: Data {
        switch self {
        case .done(let signature): return Wire.u8(0) + (signature.map { Wire.string($0) } ?? Data())
        case .declined: return Wire.u8(1)
        case .closed(let cause): return Data([2, cause.rawValue])
        case .cannotAskNow: return Wire.u8(3)
        case .failed(let reason, let domain, let code, let text):
            return Data([4, reason.rawValue]) + Wire.string(domain) + Wire.i64(code) + Wire.string(text)
        case .keyEnded: return Wire.u8(5)
        }
    }

    /// The ending in `body`; `signed`: whether a done carries a signature.
    init?(body: Data, signed: Bool) {
        var reader = Wire.Reader(body)
        guard let ending = Ending.read(&reader, signed), reader.remaining == 0 else { return nil }
        self = ending
    }

    private static func read(_ reader: inout Wire.Reader, _ signed: Bool) -> Ending? {
        switch reader.u8() {
        case 0?: return signed ? reader.string().map { Ending.done($0) } : .done(nil)
        case 1?: return .declined
        case 2?: return reader.u8().flatMap(Closing.init(rawValue:)).map(Ending.closed)
        case 3?: return .cannotAskNow
        case 4?:
            guard let reason = reader.u8().flatMap(FailReason.init(rawValue:)), let domain = reader.text(),
                let code = reader.i64(), let text = reader.text()
            else { return nil }
            return .failed(reason, domain: domain, code: code, text: text)
        case 5?: return .keyEnded
        default: return nil
        }
    }
}

/// One key as list reports it.
struct ListedKey: Equatable {
    let blob: Data
    let meta: Data
    let protection: Protection
    let purpose: Purpose
    let ended: Bool
}

enum Reply: Equatable {
    case ok(Data)
    case error(String)

    static func version(asks: Bool) -> Reply { .ok(Wire.u32(HolderProtocol.version) + Wire.u8(asks ? 1 : 0)) }

    static func list(_ keys: [ListedKey]) -> Reply {
        .ok(keys.reduce(Wire.u32(UInt32(keys.count))) { body, key in
            body + Wire.string(key.blob) + Wire.string(key.meta)
                + Data([key.protection.rawValue, key.purpose.rawValue, key.ended ? 1 : 0])
        })
    }

    static func created(_ blob: Data) -> Reply { .ok(Wire.string(blob)) }

    static func ending(_ ending: Ending) -> Reply { .ok(ending.body) }

    var message: Data {
        switch self {
        case .ok(let body): return Wire.u8(0) + body
        case .error(let text): return Wire.u8(1) + Data(text.utf8)
        }
    }

    init?(message: Data) {
        var reader = Wire.Reader(message)
        let body = { Data(message.dropFirst()) }
        switch reader.u8() {
        case 0?: self = .ok(body())
        case 1?:
            guard let text = Wire.text(body()) else { return nil }
            self = .error(text)
        default: return nil
        }
    }

    /// The version and whether the holder asks, in the ok body of a version reply.
    static func readVersion(_ body: Data) -> (version: UInt32, asks: Bool)? {
        var reader = Wire.Reader(body)
        guard let version = reader.u32(), let asks = reader.u8(), asks <= 1, reader.remaining == 0 else { return nil }
        return (version, asks == 1)
    }

    /// The keys in the ok body of a list reply.
    static func readList(_ body: Data) -> [ListedKey]? {
        var reader = Wire.Reader(body)
        guard let count = reader.u32() else { return nil }
        var keys: [ListedKey] = []
        for _ in 0..<count {
            guard let blob = reader.string(), let meta = reader.string(),
                let protection = reader.u8().flatMap(Protection.init(rawValue:)),
                let purpose = reader.u8().flatMap(Purpose.init(rawValue:)),
                let state = reader.u8(), state <= 1
            else { return nil }
            keys.append(ListedKey(blob: blob, meta: meta, protection: protection, purpose: purpose, ended: state == 1))
        }
        return reader.remaining == 0 ? keys : nil
    }

    /// The blob in the ok body of a create reply.
    static func readCreated(_ body: Data) -> Data? {
        var reader = Wire.Reader(body)
        let blob = reader.string()
        return reader.remaining == 0 ? blob : nil
    }
}
