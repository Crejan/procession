// The operations: ../../doc/holder-protocol.md, section 4.2.

import Foundation

final class Holder<S: Signer>: Answering {
    private let signer: S
    private let store: KeyStore

    init(signer: S, store: KeyStore) {
        self.signer = signer
        self.store = store
    }

    let asks = true

    func list() -> Reply {
        switch store.keys() {
        case .success(let keys): return .list(keys.map(Self.listed))
        case .failure(let error): return .error("the keys cannot be read: \(Self.told(error))")
        }
    }

    func create(keyType: String, meta: Data, protection: Protection, purpose: Purpose) -> Reply {
        guard keyType.utf8.elementsEqual("ecdsa-p256".utf8) else { return .error("this holder makes ecdsa-p256 keys only") }
        guard purpose.fitting == protection else { return .error("the protection does not fit the purpose") }
        let keys: [StoredKey]
        switch store.keys() {
        case .success(let all): keys = all
        case .failure(let error): return .error("the keys cannot be read: \(Self.told(error))")
        }
        switch signer.makeKey(protection) {
        case .failure(let error):
            return .error("no key was made: \(Self.told(error))")
        case .success(let made):
            let blob = SSHKey.blob(point: made.point)
            let key = StoredKey(blob: blob, meta: meta, protection: protection, purpose: purpose)
            guard Reply.list((keys + [key]).map(Self.listed)).message.count <= HolderProtocol.maxMessage else {
                return .error("no key was made: the list of keys would be longer than a message may be")
            }
            if let error = store.add(key, handle: made.handle) {
                return .error("no key was made: \(Self.told(error))")
            }
            return .created(blob)
        }
    }

    func sign(blob: Data, data: Data, words: String, call: Call) -> Reply {
        withKey(blob, words) { key in
            switch signature(key, data, words, call) {
            case .signed(let signature): return .done(signature)
            case .not(let ending, _): return ending
            }
        }
    }

    func check(words: String, call: Call) -> Reply {
        guard Words.fit(words) else { return .ending(.words) }
        let prompt = Words.prompt(Words.check, words)
        return .ending(Self.withoutKeyEnded(asking(prompt, call) { $0.authenticateOwner(prompt) }))
    }

    func retire(blob: Data, words: String, call: Call) -> Reply {
        withKey(blob, words) { key in
            if key.protection == .presence, !key.ended {
                let fixed = Data("pledge-holder retire v1".utf8) + key.blob
                if case .not(let ending, let error) = signature(key, fixed, words, call) {
                    return Self.withoutKeyEnded((ending, error))
                }
            }
            return store.remove(key).map(Endings.failed) ?? .done(nil)
        }
    }

    /// The ending of `act` on the key of `blob`, once there is one and the words fit. No handle is read for words
    /// that do not fit.
    private func withKey(_ blob: Data, _ words: String, _ act: (StoredKey) -> Ending) -> Reply {
        switch store.has(blob) {
        case .failure(let error): return .ending(Endings.failed(error))
        case .success(false): return .error("no such key")
        case .success(true): break
        }
        guard Words.fit(words) else { return .ending(.words) }
        switch store.key(blob) {
        case .failure(let error): return .ending(Endings.failed(error))
        case .success(nil): return .error("no such key")
        case .success(let key?): return .ending(act(key))
        }
    }

    private enum Outcome {
        case signed(Data)
        case not(Ending, SystemError?)
    }

    /// One signature by `key`, under its protection. A key that turns out to have ended is marked.
    private func signature(_ key: StoredKey, _ data: Data, _ words: String, _ call: Call) -> Outcome {
        if key.ended { return .not(.keyEnded, nil) }
        let outcome = attempt(key, data, words, call)
        if case .not(.keyEnded, _) = outcome, let error = store.end(key) {
            Log.line("a key that has ended could not be marked: \(Self.told(error))")
        }
        return outcome
    }

    private func attempt(_ key: StoredKey, _ data: Data, _ words: String, _ call: Call) -> Outcome {
        let handle: Handle
        switch store.handle(key) {
        case .failure(let error): return .not(Endings.failed(error), error)
        case .success(nil): return .not(.keyEnded, nil)
        case .success(let read?): handle = read
        }
        guard let point = SSHKey.point(of: key.blob) else { return Self.failed("the key's blob does not read") }
        var signed: Data?
        let sign = { (context: S.Context?) -> SystemError? in
            switch self.signer.sign(data, handle, point: point, context: context) {
            case .failure(let error): return error
            case .success(let raw):
                signed = SSHKey.signature(raw: raw)
                return signed == nil ? .holder("a signature of \(raw.count) bytes") : nil
            }
        }
        switch key.protection {
        case .none:
            if let error = sign(nil) { return .not(Endings.of(error, closed: nil), error) }
        case .presence:
            guard let fixed = Words.fixed(key.purpose) else { return Self.failed("no fixed words for this key") }
            let (ending, error) = asking(Words.prompt(fixed, words), call) { sign($0) }
            guard ending == .done(nil) else { return .not(ending, error) }
        }
        return signed.map(Outcome.signed) ?? Self.failed("no signature")
    }

    /// Asks the person once: one fresh context, invalidated before this returns, on every path, and before that when
    /// the call is stopped or its time is up. A yes that comes after that is none.
    private func asking(
        _ prompt: String, _ call: Call, _ asked: (S.Context) -> SystemError?
    ) -> (Ending, SystemError?) {
        if let closing = call.closing { return (.closed(closing), nil) }
        let context = signer.freshContext(prompt)
        let watched = DispatchSemaphore(value: 0)
        Thread { [weak context] in
            if call.waitToClose() { context?.invalidate() }
            watched.signal()
        }.start()
        let error = asked(context)
        let closing = call.answered()
        watched.wait()
        context.invalidate()
        if let error { return (Endings.of(error, closed: closing), error) }
        return (closing.map(Ending.closed) ?? .done(nil), nil)
    }

    /// Check and retire never end in key-ended: there it is a failure with what the system said.
    private static func withoutKeyEnded(_ ending: (Ending, SystemError?)) -> Ending {
        guard ending.0 == .keyEnded else { return ending.0 }
        return Endings.failed(ending.1 ?? .holder("the key has ended"))
    }

    private static func failed(_ text: String) -> Outcome {
        let error = SystemError.holder(text)
        return .not(Endings.failed(error), error)
    }

    private static func listed(_ key: StoredKey) -> ListedKey {
        ListedKey(blob: key.blob, meta: key.meta, protection: key.protection, purpose: key.purpose, ended: key.ended)
    }

    private static func told(_ error: SystemError) -> String { "\(error.domain) \(error.code): \(error.text)" }
}

/// Lines of diagnosis, on standard error. Never a key, a handle, a signature or the words of a prompt.
enum Log {
    static func line(_ text: String) {
        FileHandle.standardError.write(Data("pledge-key-holder: \(text)\n".utf8))
    }
}
