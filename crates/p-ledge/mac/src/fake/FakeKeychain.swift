import Foundation

/// Keychain items in memory, answering with the statuses the keychain was seen to give.
final class FakeKeychain: Keychain {
    static let notFound = status(-25300)
    static let denied = status(-128)
    /// What a read of another program's item gives, with the keychain's dialogs turned off.
    static let refused = status(-25293)

    struct Name: Hashable {
        let service: String
        let account: String
    }

    var items: [Name: Data] = [:]
    /// Services whose items are there and whose secrets the keychain does not give: another program's items.
    var denying: Set<String> = []
    /// Services that take no new item, and that let none be deleted.
    var full: Set<String> = []
    var stuck: Set<String> = []
    private(set) var reads: [String] = []

    private static func status(_ code: Int64) -> SystemError {
        SystemError(domain: NSOSStatusErrorDomain, code: code, text: "keychain status \(code)")
    }

    func add(_ service: String, _ account: String, label: String, secret: Data) -> SystemError? {
        if full.contains(service) { return Self.status(-61) }
        let name = Name(service: service, account: account)
        if items[name] != nil { return Self.status(-25299) }
        items[name] = secret
        return nil
    }

    func read(_ service: String, _ account: String) -> Result<Data, SystemError> {
        reads.append(service)
        guard let secret = items[Name(service: service, account: account)] else { return .failure(Self.notFound) }
        return denying.contains(service) ? .failure(Self.refused) : .success(secret)
    }

    func has(_ service: String, _ account: String) -> Result<Bool, SystemError> {
        .success(items[Name(service: service, account: account)] != nil)
    }

    func delete(_ service: String, _ account: String) -> SystemError? {
        if stuck.contains(service) { return Self.denied }
        return items.removeValue(forKey: Name(service: service, account: account)) == nil ? Self.notFound : nil
    }

    func accounts(_ service: String) -> Result<[String], SystemError> {
        .success(items.keys.filter { $0.service == service }.map(\.account))
    }
}
