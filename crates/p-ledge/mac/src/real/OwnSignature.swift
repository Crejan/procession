import Foundation
import Security

/// Exists only in a program whose own signature was read and found good; the keychain is opened with it.
struct SignedBuild {
    struct Refused: Error {
        let why: String
    }

    /// The team the program was built for, which signed it.
    let team: String
    /// The holder identifier: the code signing identifier the program is signed under.
    let identifier: String

    /// The access group of every item the holder keeps.
    var group: String { BuildSignature.group(team: team, identifier: identifier) }

    /// `team` is the team the program was built for.
    init(team: String) throws {
        guard BuildSignature.isTeam(team) else { throw Refused(why: "it was built for no team") }
        let facts = try Self.facts(team)
        if let why = BuildSignature.refusal(facts, team: team) { throw Refused(why: why) }
        guard let identifier = facts.identifier else { throw Refused(why: "its identifier does not read") }
        self.team = team
        self.identifier = identifier
    }

    /// The identifier the program says it is signed under, before the build is judged: for the log of a refusal too.
    static func ownIdentifier() -> String? {
        guard let (_, staticCode) = try? ownCode(),
            let onDisk = try? information(staticCode, kSecCSSigningInformation)
        else { return nil }
        return onDisk[kSecCodeInfoIdentifier as String] as? String
    }

    private static func ownCode() throws -> (SecCode, SecStaticCode) {
        var code: SecCode?
        var status = SecCodeCopySelf([], &code)
        guard status == errSecSuccess, let code else { throw Refused(why: "its code cannot be read: \(status)") }
        var staticCode: SecStaticCode?
        status = SecCodeCopyStaticCode(code, [], &staticCode)
        guard status == errSecSuccess, let staticCode else { throw Refused(why: "its file cannot be read: \(status)") }
        return (code, staticCode)
    }

    private static func facts(_ team: String) throws -> CodeFacts {
        let (code, staticCode) = try ownCode()
        var requirement: SecRequirement?
        let status = SecRequirementCreateWithString(BuildSignature.requirement(team) as CFString, [], &requirement)
        guard status == errSecSuccess, let requirement else {
            throw Refused(why: "the requirement on its signature does not read: \(status)")
        }
        let onDisk = try information(staticCode, kSecCSSigningInformation | kSecCSRequirementInformation)
        // The same call takes the running code, for what only it has.
        let running = try information(unsafeBitCast(code, to: SecStaticCode.self), kSecCSDynamicInformation)
        let entitlements: [String: Entitlement]? =
            onDisk[kSecCodeInfoEntitlements as String] == nil
            ? [:] : (onDisk[kSecCodeInfoEntitlementsDict as String] as? [String: Any]).map { $0.mapValues(entitlement) }
        return CodeFacts(
            satisfies: SecCodeCheckValidity(code, [], requirement) == errSecSuccess,
            flags: (onDisk[kSecCodeInfoFlags as String] as? NSNumber)?.uint32Value ?? 0,
            status: (running[kSecCodeInfoStatus as String] as? NSNumber)?.uint32Value ?? 0,
            identifier: onDisk[kSecCodeInfoIdentifier as String] as? String,
            entitlements: entitlements)
    }

    private static func entitlement(_ value: Any) -> Entitlement {
        if let text = value as? String { return .text(text) }
        if let texts = value as? [String] { return .texts(texts) }
        return .other
    }

    private static func information(_ code: SecStaticCode, _ flags: UInt32) throws -> [String: Any] {
        var found: CFDictionary?
        let status = SecCodeCopySigningInformation(code, SecCSFlags(rawValue: flags), &found)
        guard status == errSecSuccess, let found = found as? [String: Any] else {
            throw Refused(why: "its signature cannot be read: \(status)")
        }
        return found
    }
}
