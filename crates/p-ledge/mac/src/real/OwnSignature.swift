import Foundation
import Security

/// Exists only in a program whose own signature was read and found good; the keychain is opened with it.
struct SignedBuild {
    struct Refused: Error {
        let why: String
    }

    /// `team` is the team the program was built for.
    init(team: String) throws {
        guard BuildSignature.isTeam(team) else { throw Refused(why: "it was built for no team") }
        if let why = BuildSignature.refusal(try Self.facts(team)) { throw Refused(why: why) }
    }

    private static func facts(_ team: String) throws -> CodeFacts {
        var code: SecCode?
        var status = SecCodeCopySelf([], &code)
        guard status == errSecSuccess, let code else { throw Refused(why: "its code cannot be read: \(status)") }
        var requirement: SecRequirement?
        status = SecRequirementCreateWithString(BuildSignature.requirement(team) as CFString, [], &requirement)
        guard status == errSecSuccess, let requirement else {
            throw Refused(why: "the requirement on its signature does not read: \(status)")
        }
        var staticCode: SecStaticCode?
        status = SecCodeCopyStaticCode(code, [], &staticCode)
        guard status == errSecSuccess, let staticCode else { throw Refused(why: "its file cannot be read: \(status)") }
        let onDisk = try information(staticCode, kSecCSSigningInformation | kSecCSRequirementInformation)
        // The same call takes the running code, for what only it has.
        let running = try information(unsafeBitCast(code, to: SecStaticCode.self), kSecCSDynamicInformation)
        let entitlements: [String]? =
            onDisk[kSecCodeInfoEntitlements as String] == nil
            ? [] : (onDisk[kSecCodeInfoEntitlementsDict as String] as? [String: Any]).map { Array($0.keys) }
        return CodeFacts(
            satisfies: SecCodeCheckValidity(code, [], requirement) == errSecSuccess,
            flags: (onDisk[kSecCodeInfoFlags as String] as? NSNumber)?.uint32Value ?? 0,
            status: (running[kSecCodeInfoStatus as String] as? NSNumber)?.uint32Value ?? 0,
            entitlements: entitlements)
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
