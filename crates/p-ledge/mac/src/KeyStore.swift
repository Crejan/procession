// Where the keys are kept: keychain items of this program's own (ADR
// mac-key-handles-and-the-identity-on-the-same-mac).
//
// A key is two items, both named by the SHA-256 of its public blob: its description, and its handle together with the
// SHA-256 of that description. An item's access list keeps other programs from reading it, not from writing or
// deleting it, so a description counts for a signature only if the handle's item vouches for it: without the handle
// nobody can write one that does. A third item marks a key that has ended.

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
    }

    private let keychain: Keychain

    init(_ keychain: Keychain) { self.keychain = keychain }

    static func account(_ blob: Data) -> String {
        SHA256.hash(data: blob).map { String(format: "%02x", $0) }.joined()
    }

    /// Every key. One that cannot be read is an error: a key is never silently absent.
    func keys() -> Result<[StoredKey], SystemError> {
        keychain.accounts(Service.key).flatMap { accounts in
            var keys: [StoredKey] = []
            for account in accounts.sorted() {
                switch read(account) {
                case .success(let key?): keys.append(key)
                case .success(nil): continue
                case .failure(let error): return .failure(error)
                }
            }
            return .success(keys)
        }
    }

    /// Every key as list shows it. Each handle is read and let go unused: a key whose handle cannot be had (gone,
    /// refused, or not the one stored with the key) signs nothing, and is shown as ended while that lasts.
    func listing() -> Result<[StoredKey], SystemError> {
        keys().map { keys in
            keys.map { key in
                var key = key
                if !key.ended, case .failure = handle(key) { key.ended = true }
                return key
            }
        }
    }

    /// The key of `blob`; nil if there is none.
    func key(_ blob: Data) -> Result<StoredKey?, SystemError> { read(Self.account(blob)) }

    private func read(_ account: String) -> Result<StoredKey?, SystemError> {
        switch keychain.read(Service.key, account) {
        case .failure(let error):
            return error.isNotFound ? .success(nil) : .failure(error)
        case .success(let description):
            guard var key = StoredKey(description: description), Self.account(key.blob) == account else {
                return .failure(.holder("the keychain item of the key \(account) is not a key's description"))
            }
            return hasEnded(account).map { ended in
                key.ended = ended
                return key
            }
        }
    }

    private func hasEnded(_ account: String) -> Result<Bool, SystemError> {
        keychain.has(Service.ended, account).flatMap { marked in
            marked ? .success(true) : keychain.has(Service.handle, account).map { !$0 }
        }
    }

    /// Keeps a new key. The description comes first: a handle without one would be a key nobody sees.
    func add(_ key: StoredKey, handle: Handle) -> SystemError? {
        let account = Self.account(key.blob)
        let label = "pledge key, \(key.purpose)"
        let description = key.description
        if let error = keychain.add(Service.key, account, label: label, secret: description) { return error }
        let secret = Handle(
            Wire.u8(1) + Wire.string(Data(SHA256.hash(data: description))) + Wire.string(handle.bytes))
        if let error = keychain.add(Service.handle, account, label: label + ", handle", secret: secret.bytes) {
            _ = keychain.delete(Service.key, account)
            return error
        }
        return nil
    }

    /// The handle of `key`, for one signature.
    func handle(_ key: StoredKey) -> Result<Handle, SystemError> {
        keychain.read(Service.handle, Self.account(key.blob)).flatMap { secret in
            var reader = Wire.Reader(secret)
            guard reader.u8() == 1, let vouched = reader.string(), let handle = reader.string().map(Handle.init),
                reader.remaining == 0
            else { return .failure(.holder("the keychain item of the key's handle does not read")) }
            guard vouched == Data(SHA256.hash(data: key.description)) else {
                return .failure(.holder("the key's description is not the one its handle was stored with"))
            }
            return .success(handle)
        }
    }

    /// Marks a key as ended, from now on.
    func end(_ key: StoredKey) -> SystemError? {
        let label = "pledge key, \(key.purpose), ended"
        let error = keychain.add(Service.ended, Self.account(key.blob), label: label, secret: Data([1]))
        return error?.isDuplicate == true ? nil : error
    }

    /// Deletes a key. The handle goes first: what is left after a failure is listed as ended.
    func remove(_ key: StoredKey) -> SystemError? {
        for service in [Service.handle, Service.ended, Service.key] {
            if let error = keychain.delete(service, Self.account(key.blob)), !error.isNotFound { return error }
        }
        return nil
    }
}
