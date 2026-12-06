// Where the keys are kept: items of the data protection keychain in the holder's access group (ADR
// mac-holder-binds-each-request-to-pledge, "The data protection keychain").
//
// The group keeps the items from every program the system does not let into it. A program the developer identity signs
// with the group is let in. The holder keeps one secret of its own all the same, and every item it makes for a key
// carries a tag made with it: an item without a good tag is no key (ADR mac-holder-tags-its-own-keys). The tag is a
// second line against what the group does not hold, not against a program that is in it.
//
// A key is two items, both named by the SHA-256 of its public blob: its description with a tag, and its description
// once more with its handle and a tag over both. Either one alone shows that the key is the holder's own; only both,
// alike, make a key that signs. A third item marks a key that has ended.

import CryptoKit
import Foundation

/// The keychain, as far as this holder uses it. Nil, or an empty result, is success; every item is read and written
/// whole.
protocol Keychain: AnyObject {
    func add(_ service: String, _ account: String, label: String, secret: Data) -> SystemError?
    func read(_ service: String, _ account: String) -> Result<Data, SystemError>
    /// Whether the item is there; reads no secret.
    func has(_ service: String, _ account: String) -> Result<Bool, SystemError>
    func delete(_ service: String, _ account: String) -> SystemError?
    /// The account of every item of `service`; reads no secret.
    func accounts(_ service: String) -> Result<[String], SystemError>
}

extension SystemError {
    /// The keychain's "not found". Any other status is a refusal.
    var isNotFound: Bool { domain == NSOSStatusErrorDomain && code == -25300 }
    var isDuplicate: Bool { domain == NSOSStatusErrorDomain && code == -25299 }
}

struct StoredKey: Equatable {
    let blob: Data
    let meta: Data
    let protection: Protection
    let purpose: Purpose
    var ended = false

    var description: Data {
        Wire.u8(1) + Wire.string(blob) + Wire.string(meta) + Data([protection.rawValue, purpose.rawValue])
    }

    init(blob: Data, meta: Data, protection: Protection, purpose: Purpose) {
        self.blob = blob
        self.meta = meta
        self.protection = protection
        self.purpose = purpose
    }

    init?(description: Data) {
        var reader = Wire.Reader(description)
        guard reader.u8() == 1, let blob = reader.string(), SSHKey.point(of: blob) != nil, let meta = reader.string(),
            let protection = reader.u8().flatMap(Protection.init(rawValue:)),
            let purpose = reader.u8().flatMap(Purpose.init(rawValue:)), purpose != .notKept,
            purpose.fitting == protection, reader.remaining == 0
        else { return nil }
        self.init(blob: blob, meta: meta, protection: protection, purpose: purpose)
    }
}

final class KeyStore {
    enum Service {
        static let key = "pledge-key-holder.key"
        static let handle = "pledge-key-holder.handle"
        static let ended = "pledge-key-holder.ended"
        static let secret = "pledge-key-holder.secret"
    }

    /// The account of the one item of the holder's secret.
    static let secretAccount = "own"
    static let secretBytes = 32

    /// What a tag is over, so that a tag for one kind of item is none for the other.
    private enum Tagged {
        static let description = "pledge-key-holder description v1"
        static let handle = "pledge-key-holder handle v1"
    }

    private let keychain: Keychain

    init(_ keychain: Keychain) { self.keychain = keychain }

    static func account(_ blob: Data) -> String {
        SHA256.hash(data: blob).map { String(format: "%02x", $0) }.joined()
    }

    private static func tagged(_ what: String, _ parts: [Data]) -> Data {
        parts.reduce(Data(what.utf8)) { $0 + Wire.string($1) }
    }

    /// The tag of `parts` as `what`: HMAC-SHA-256 with the holder's secret.
    private static func tag(_ what: String, _ parts: [Data], _ secret: Handle) -> Data {
        Data(HMAC<SHA256>.authenticationCode(for: tagged(what, parts), using: SymmetricKey(data: secret.bytes)))
    }

    private static func good(_ tag: Data, _ what: String, _ parts: [Data], _ secret: Handle) -> Bool {
        HMAC<SHA256>.isValidAuthenticationCode(
            tag, authenticating: tagged(what, parts), using: SymmetricKey(data: secret.bytes))
    }

    /// The item of a key's description: the description and its tag.
    static func descriptionItem(_ description: Data, _ secret: Handle) -> Data {
        Wire.u8(2) + Wire.string(description) + Wire.string(tag(Tagged.description, [description], secret))
    }

    /// The item of a key's handle: the description, the handle and a tag over both.
    static func handleItem(_ description: Data, _ handle: Handle, _ secret: Handle) -> Data {
        Wire.u8(2) + Wire.string(description) + Wire.string(handle.bytes)
            + Wire.string(tag(Tagged.handle, [description, handle.bytes], secret))
    }

    /// The item of the holder's secret.
    static func secretItem(_ secret: Handle) -> Data { Wire.u8(1) + Wire.string(secret.bytes) }

    /// The holder's secret, for this one call. Nil if there is none: then no item is a key. An item in its place
    /// that cannot be read, or is no secret, is an error and is never replaced.
    private func secret() -> Result<Handle?, SystemError> {
        switch keychain.read(Service.secret, Self.secretAccount) {
        case .failure(let error):
            return error.isNotFound ? .success(nil) : .failure(error)
        case .success(let item):
            var reader = Wire.Reader(item)
            guard reader.u8() == 1, let bytes = reader.string(), bytes.count == Self.secretBytes, reader.remaining == 0
            else { return .failure(.holder("the keychain item in the place of the holder's secret is not one")) }
            return .success(Handle(bytes))
        }
    }

    /// The key a description item is of, if the item is the holder's own.
    private static func described(_ item: Data, _ account: String, _ secret: Handle) -> StoredKey? {
        var reader = Wire.Reader(item)
        guard reader.u8() == 2, let description = reader.string(), let tag = reader.string(), reader.remaining == 0,
            good(tag, Tagged.description, [description], secret), let key = StoredKey(description: description),
            Self.account(key.blob) == account
        else { return nil }
        return key
    }

    /// The key a handle item is of, and its handle, if the item is the holder's own.
    private static func held(_ item: Data, _ account: String, _ secret: Handle) -> (key: StoredKey, handle: Handle)? {
        var reader = Wire.Reader(item)
        guard reader.u8() == 2, let description = reader.string(), let handle = reader.string(),
            let tag = reader.string(), reader.remaining == 0,
            good(tag, Tagged.handle, [description, handle], secret), let key = StoredKey(description: description),
            Self.account(key.blob) == account
        else { return nil }
        return (key, Handle(handle))
    }

    private func ownDescription(_ account: String, _ secret: Handle) -> StoredKey? {
        (try? keychain.read(Service.key, account).get()).flatMap { Self.described($0, account, secret) }
    }

    private func ownHandle(_ account: String, _ secret: Handle) -> (key: StoredKey, handle: Handle)? {
        (try? keychain.read(Service.handle, account).get()).flatMap { Self.held($0, account, secret) }
    }

    /// What the keychain holds of the key `account`, as far as it is the holder's own. An item that is not there,
    /// cannot be read or has no good tag counts for nothing. Nil: nothing of the holder's own, so no key. The handle
    /// comes only with a key that signs: both items the holder's own, of one description, and no mark that it ended.
    private func own(_ account: String, _ secret: Handle) -> (key: StoredKey, handle: Handle?)? {
        let description = ownDescription(account, secret)
        let handle = ownHandle(account, secret)
        guard var key = description ?? handle?.key else { return nil }
        let marked = (try? keychain.has(Service.ended, account).get()) ?? true
        if let handle, description == handle.key, !marked { return (key, handle.handle) }
        key.ended = true
        return (key, nil)
    }

    /// Every key of the holder's own, as list shows it: one that cannot sign as ended. What a planted item says is
    /// not listed. Each handle is read for this and let go unused.
    func keys() -> Result<[StoredKey], SystemError> {
        secret().flatMap { secret in
            guard let secret else { return .success([]) }
            return keychain.accounts(Service.key).flatMap { described in
                keychain.accounts(Service.handle).map { held in
                    Set(described).union(held).sorted().compactMap { own($0, secret)?.key }
                }
            }
        }
    }

    /// Whether the holder has a key of `blob`. Where the description shows it, the handle is not read.
    func has(_ blob: Data) -> Result<Bool, SystemError> {
        secret().map { secret in
            guard let secret else { return false }
            let account = Self.account(blob)
            return ownDescription(account, secret) != nil || ownHandle(account, secret) != nil
        }
    }

    /// The key of `blob`; nil if the holder has none.
    func key(_ blob: Data) -> Result<StoredKey?, SystemError> {
        secret().map { secret in secret.flatMap { own(Self.account(blob), $0)?.key } }
    }

    /// Keeps a new key, its items tagged with the holder's secret. Where there is no secret yet, one is made here,
    /// with this key, and goes again if the key is not kept. The description comes first: a handle without one
    /// would be a key nobody sees.
    func add(_ key: StoredKey, handle: Handle) -> SystemError? {
        let secret: Handle
        var made = false
        switch self.secret() {
        case .failure(let error): return error
        case .success(let found?): secret = found
        case .success(nil):
            var system = SystemRandomNumberGenerator()
            secret = Handle(Data((0..<Self.secretBytes).map { _ in UInt8.random(in: .min ... .max, using: &system) }))
            let item = Handle(Self.secretItem(secret))
            let label = "pledge key holder, its own secret"
            if let error = keychain.add(Service.secret, Self.secretAccount, label: label, secret: item.bytes) {
                return error
            }
            made = true
        }
        let account = Self.account(key.blob)
        let label = "pledge key, \(key.purpose)"
        let description = key.description
        var kept: [String] = []
        let item = Handle(Self.handleItem(description, handle, secret))
        for (service, label, bytes) in [
            (Service.key, label, Self.descriptionItem(description, secret)),
            (Service.handle, label + ", handle", item.bytes),
        ] {
            if let error = keychain.add(service, account, label: label, secret: bytes) {
                for service in kept { _ = keychain.delete(service, account) }
                if made { _ = keychain.delete(Service.secret, Self.secretAccount) }
                return error
            }
            kept.append(service)
        }
        return nil
    }

    /// The handle of `key`, for one signature, checked again now. Nil if what is there is no longer the handle the
    /// holder stored with this key: the key has ended.
    func handle(_ key: StoredKey) -> Result<Handle?, SystemError> {
        secret().map { secret in
            guard let secret, let mine = own(Self.account(key.blob), secret), mine.key == key else { return nil }
            return mine.handle
        }
    }

    /// Marks a key as ended, from now on.
    func end(_ key: StoredKey) -> SystemError? {
        let label = "pledge key, \(key.purpose), ended"
        let error = keychain.add(Service.ended, Self.account(key.blob), label: label, secret: Data([1]))
        return error?.isDuplicate == true ? nil : error
    }

    /// Deletes a key, with whatever lies in its items' places. The handle goes first: what is left after a failure
    /// is listed as ended. The secret goes with the last item: it has nothing left to vouch for.
    func remove(_ key: StoredKey) -> SystemError? {
        for service in [Service.handle, Service.ended, Service.key] {
            if let error = keychain.delete(service, Self.account(key.blob)), !error.isNotFound { return error }
        }
        let left = [Service.handle, Service.key].map { (try? keychain.accounts($0).get())?.isEmpty ?? false }
        if left == [true, true] { _ = keychain.delete(Service.secret, Self.secretAccount) }
        return nil
    }
}
