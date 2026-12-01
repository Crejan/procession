import CryptoKit
import Foundation
import LocalAuthentication
import Security

extension LAContext: PresenceContext {
    func authenticateOwner(_ prompt: String) -> SystemError? {
        final class Answer: @unchecked Sendable {
            let given = DispatchSemaphore(value: 0)
            var error: SystemError? = .holder("no answer")
        }
        let answer = Answer()
        // Touch ID, or the login password.
        evaluatePolicy(.deviceOwnerAuthentication, localizedReason: prompt) { yes, failure in
            answer.error = yes ? nil : failure.map(SystemError.init) ?? .holder("neither a yes nor an error")
            answer.given.signal()
        }
        answer.given.wait()
        return answer.error
    }
}

/// Keys in the Secure Enclave: after first unlock, on this device only; with presence, Touch ID or the login password
/// at every signature.
final class SecureEnclaveSigner: Signer {
    func freshContext(_ prompt: String) -> LAContext {
        let context = LAContext()
        context.localizedReason = prompt
        context.touchIDAuthenticationAllowableReuseDuration = 0
        return context
    }

    func makeKey(_ protection: Protection) -> Result<(handle: Handle, point: Data), SystemError> {
        guard SecureEnclave.isAvailable else { return .failure(.holder("no Secure Enclave")) }
        var flags: SecAccessControlCreateFlags = [.privateKeyUsage]
        if protection == .presence { flags.insert(.userPresence) }
        var error: Unmanaged<CFError>?
        guard
            let access = SecAccessControlCreateWithFlags(
                nil, kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, flags, &error)
        else {
            return .failure(error.map { SystemError($0.takeRetainedValue()) } ?? .holder("no access control"))
        }
        do {
            let key = try SecureEnclave.P256.Signing.PrivateKey(accessControl: access)
            return .success((Handle(key.dataRepresentation), key.publicKey.x963Representation))
        } catch {
            return .failure(SystemError(error))
        }
    }

    func sign(_ data: Data, _ handle: Handle, point: Data, context: LAContext?) -> Result<Data, SystemError> {
        do {
            let key = try SecureEnclave.P256.Signing.PrivateKey(
                dataRepresentation: handle.bytes, authenticationContext: context)
            guard key.publicKey.x963Representation == point else {
                return .failure(.holder("the handle is another key's"))
            }
            return .success(try key.signature(for: data).rawRepresentation)
        } catch {
            return .failure(SystemError(error))
        }
    }
}
