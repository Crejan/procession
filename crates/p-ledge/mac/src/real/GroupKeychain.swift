import Foundation
import Security

/// Items of the data protection keychain in the holder's access group: the system gives them to a program it lets into
/// that group and to no other (ADR mac-holder-binds-each-request-to-pledge, "The data protection keychain"). The
/// file-based login keychain is never opened.
final class GroupKeychain: Keychain {
    private let group: String

    /// Only for a build that has shown its signature, which names the group.
    init(_ build: SignedBuild) { group = build.group }

    private func query(_ service: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecUseDataProtectionKeychain as String: true,
            kSecAttrAccessGroup as String: group,
            kSecAttrSynchronizable as String: false,
        ]
    }

    private func query(_ service: String, _ account: String) -> [String: Any] {
        query(service).merging([kSecAttrAccount as String: account]) { $1 }
    }

    func add(_ service: String, _ account: String, label: String, secret: Data) -> SystemError? {
        var item = query(service, account)
        item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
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
