import Foundation
import Security

/// Items of the login keychain, each with an access list that names this program and nobody else (way A of the ADR).
final class LoginKeychain: Keychain {
    /// Only for a build that has shown its signature: an item made by another would name that one.
    init(_: SignedBuild) throws {
        // The keychain never asks the person for this program: what its access list does not allow is refused. A
        // dialog of the keychain would end at no deadline and no stop.
        let status = SecKeychainSetUserInteractionAllowed(false)
        guard status == errSecSuccess else { throw SystemError(status: status) }
    }

    private func query(_ service: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            // The keychain in a file, whose items have an access list of programs.
            kSecUseDataProtectionKeychain as String: false,
        ]
    }

    private func query(_ service: String, _ account: String) -> [String: Any] {
        query(service).merging([kSecAttrAccount as String: account]) { $1 }
    }

    /// An access list of this program: the system takes the requirement from its signature.
    private func thisProgramOnly(_ label: String) throws -> SecAccess {
        var program: SecTrustedApplication?
        var status = SecTrustedApplicationCreateFromPath(nil, &program)
        guard status == errSecSuccess, let program else { throw SystemError(status: status) }
        var access: SecAccess?
        status = SecAccessCreate(label as CFString, [program] as CFArray, &access)
        guard status == errSecSuccess, let access else { throw SystemError(status: status) }
        return access
    }

    func add(_ service: String, _ account: String, label: String, secret: Data) -> SystemError? {
        var item = query(service, account)
        do {
            item[kSecAttrAccess as String] = try thisProgramOnly(label)
        } catch {
            return error as? SystemError ?? SystemError(error)
        }
        item[kSecAttrLabel as String] = label
        item[kSecValueData as String] = secret
        return Self.error(SecItemAdd(item as CFDictionary, nil))
    }

    func read(_ service: String, _ account: String) -> Result<Data, SystemError> {
        var query = query(service, account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var found: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &found)
        if let error = Self.error(status) { return .failure(error) }
        guard let secret = found as? Data else { return .failure(.holder("a keychain item without a secret")) }
        return .success(secret)
    }

    func has(_ service: String, _ account: String) -> Result<Bool, SystemError> {
        var query = query(service, account)
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        guard let error = Self.error(SecItemCopyMatching(query as CFDictionary, nil)) else { return .success(true) }
        return error.isNotFound ? .success(false) : .failure(error)
    }

    func delete(_ service: String, _ account: String) -> SystemError? {
        Self.error(SecItemDelete(query(service, account) as CFDictionary))
    }

    func accounts(_ service: String) -> Result<[String], SystemError> {
        var query = query(service)
        query[kSecReturnAttributes as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitAll
        var found: CFTypeRef?
        if let error = Self.error(SecItemCopyMatching(query as CFDictionary, &found)) {
            return error.isNotFound ? .success([]) : .failure(error)
        }
        guard let items = found as? [[String: Any]] else { return .failure(.holder("a keychain list that does not read")) }
        var accounts: [String] = []
        for item in items {
            guard let account = item[kSecAttrAccount as String] as? String else {
                return .failure(.holder("a keychain item without an account"))
            }
            accounts.append(account)
        }
        return .success(accounts)
    }

    private static func error(_ status: OSStatus) -> SystemError? {
        status == errSecSuccess ? nil : SystemError(status: status)
    }
}

extension SystemError {
    init(status: OSStatus) {
        let text = SecCopyErrorMessageString(status, nil) as String? ?? "status \(status)"
        self.init(domain: NSOSStatusErrorDomain, code: Int64(status), text: text)
    }
}
