// Stands in for the Secure Enclave and the person, in a program of its own: the Makefile compiles this directory or
// real/, never both. Its keys are made new at every start and kept nowhere.

import CryptoKit
import Foundation

/// What happens at one prompt: the last word of the prompt in square brackets, else yes. Pairs and times as observed
/// on a Mac; what was not observed (a lockout, no sensor, no finger) is `unknown`.
enum FakeStep: String, CaseIterable {
    case yes
    /// A touch after a while.
    case slow
    case cancel
    /// Nobody answers; the prompt has no end of its own.
    case hold
    /// The screen is locked: at once, without a prompt.
    case locked
    case wrongFingers = "wrong-fingers"
    /// The hardware no longer signs with the key.
    case keyEnded = "key-ended"
    /// Invalidated, but not by the holder.
    case invalidated
    case unknown
    case foreignCancel = "foreign-cancel"
    case foreignInvalidated = "foreign-invalidated"
    /// The person answers just when the prompt is being closed.
    case late
    /// The holder dies.
    case die

    static func of(_ prompt: String) -> FakeStep {
        guard prompt.hasSuffix("]"), let open = prompt.lastIndex(of: "[") else { return .yes }
        return FakeStep(rawValue: String(prompt[open...].dropFirst().dropLast())) ?? .unknown
    }

    /// The error this step ends with; nil for a yes.
    var error: SystemError? {
        let authentication = "com.apple.LocalAuthentication"
        switch self {
        case .yes, .slow, .late: return nil
        case .cancel: return SystemError(domain: authentication, code: -2, text: "Canceled by user.")
        case .hold, .invalidated: return SystemError(domain: authentication, code: -9, text: "Invalidated by client.")
        case .locked: return SystemError(domain: authentication, code: -4, text: "System authentication is running.")
        case .wrongFingers: return SystemError(domain: authentication, code: -1, text: "Application retry limit exceeded.")
        case .keyEnded: return SystemError(domain: "CryptoTokenKit", code: -3, text: "unable to sign digest")
        case .unknown: return SystemError(domain: authentication, code: -1004, text: "User interaction is required.")
        case .foreignCancel: return SystemError(domain: "CryptoTokenKit", code: -2, text: "not the person's cancel")
        case .foreignInvalidated: return SystemError(domain: NSOSStatusErrorDomain, code: -9, text: "not the holder's -9")
        case .die: return nil
        }
    }
}

final class FakeContext: PresenceContext {
    fileprivate let prompt: String
    private unowned let signer: FakeSigner
    private let condition = NSCondition()
    private var invalidated = false
    /// A context that was answered once signs again unasked.
    private var answered = false

    fileprivate init(_ prompt: String, _ signer: FakeSigner) {
        self.prompt = prompt
        self.signer = signer
    }

    func invalidate() {
        condition.lock()
        if !invalidated { signer.count { $0.invalidated += 1 } }
        invalidated = true
        condition.broadcast()
        condition.unlock()
    }

    func authenticateOwner(_ prompt: String) -> SystemError? { ask(prompt) }

    fileprivate func ask(_ prompt: String) -> SystemError? {
        condition.lock()
        defer { condition.unlock() }
        if invalidated { return SystemError(domain: "com.apple.LocalAuthentication", code: -10, text: "invalid context") }
        if answered { return nil }
        let step = FakeStep.of(prompt)
        if step != .locked { signer.count { $0.prompts.append(prompt) } }
        switch step {
        case .hold, .late:
            while !invalidated { condition.wait() }
        case .slow:
            let until = Date(timeIntervalSinceNow: 0.3)
            while !invalidated, condition.wait(until: until) {}
            if invalidated { return FakeStep.hold.error }
        case .die:
            exit(3)
        default:
            break
        }
        let error = step.error
        if error == nil { answered = true }
        return error
    }
}

final class FakeSigner: Signer {
    struct Counts {
        var contexts = 0
        var invalidated = 0
        /// The text of every prompt shown.
        var prompts: [String] = []
        /// What was signed.
        var signed: [Data] = []
    }

    private let lock = NSLock()
    private var counted = Counts()
    private var keys: [Data: (key: P256.Signing.PrivateKey, protection: Protection)] = [:]
    private var made: [() -> FakeContext?] = []

    var counts: Counts { lock.withLock { counted } }
    /// The contexts somebody still holds.
    var contextsHeld: Int { lock.withLock { made.filter { $0() != nil }.count } }

    fileprivate func count(_ change: (inout Counts) -> Void) { lock.withLock { change(&counted) } }

    func freshContext(_ prompt: String) -> FakeContext {
        let context = FakeContext(prompt, self)
        count { $0.contexts += 1 }
        lock.withLock { made.append { [weak context] in context } }
        return context
    }

    func makeKey(_ protection: Protection) -> Result<(handle: Handle, point: Data), SystemError> {
        let key = P256.Signing.PrivateKey()
        let handle = Data((0..<32).map { _ in UInt8.random(in: 0...255) })
        lock.withLock { keys[handle] = (key, protection) }
        return .success((Handle(handle), key.publicKey.x963Representation))
    }

    func sign(_ data: Data, _ handle: Handle, point: Data, context: FakeContext?) -> Result<Data, SystemError> {
        guard let (key, protection) = lock.withLock({ keys[handle.bytes] }), key.publicKey.x963Representation == point
        else { return .failure(.holder("the handle is another key's")) }
        if protection == .presence {
            // Without one the system would ask with words of its own.
            guard let context else { return .failure(.holder("a key with presence without a context")) }
            if let error = context.ask(context.prompt) { return .failure(error) }
        }
        count { $0.signed.append(data) }
        do {
            return .success(try key.signature(for: data).rawRepresentation)
        } catch {
            return .failure(SystemError(error))
        }
    }
}
