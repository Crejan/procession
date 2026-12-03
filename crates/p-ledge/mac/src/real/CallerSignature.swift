import Foundation
import Security

/// Reads the process at the other end of a connection through the audit token the kernel gives for it, and lets
/// `Caller` judge. Never its process id alone, and never the holder's parent.
final class CallerSignature: CallerCheck {
    private let requirement: SecRequirement

    /// `team` and `identifier` are the holder's team and pledge's identifier, as the program was built.
    init(team: String, identifier: String) throws {
        guard BuildSignature.isTeam(team) else { throw SignedBuild.Refused(why: "it was built for no team") }
        guard Caller.isIdentifier(identifier) else { throw SignedBuild.Refused(why: "it was built for no caller") }
        var requirement: SecRequirement?
        let text = Caller.requirement(team: team, identifier: identifier)
        let status = SecRequirementCreateWithString(text as CFString, [], &requirement)
        guard status == errSecSuccess, let requirement else {
            throw SignedBuild.Refused(why: "the requirement on its caller does not read: \(status)")
        }
        self.requirement = requirement
    }

    func refusal(_ connection: Int32) -> String? {
        do {
            return Caller.refusal(try facts(connection), effectiveUser: geteuid(), realUser: getuid())
        } catch let refused as SignedBuild.Refused {
            return refused.why
        } catch {
            return "it cannot be read"
        }
    }

    private func facts(_ connection: Int32) throws -> CallerFacts {
        var token = audit_token_t()
        var length = socklen_t(MemoryLayout<audit_token_t>.size)
        guard getsockopt(connection, SOL_LOCAL, LOCAL_PEERTOKEN, &token, &length) == 0,
            Int(length) == MemoryLayout<audit_token_t>.size
        else { throw SignedBuild.Refused(why: "the connection gives no audit token: errno \(errno)") }

        let named = [kSecGuestAttributeAudit: withUnsafeBytes(of: &token) { Data($0) }] as CFDictionary
        var code: SecCode?
        let found = SecCodeCopyGuestWithAttributes(nil, named, [], &code)
        guard found == errSecSuccess, let code else {
            throw SignedBuild.Refused(why: "its audit token names no running code: status \(found)")
        }
        let validity = SecCodeCheckValidity(code, [], requirement)
        let running = try SignedBuild.information(
            unsafeBitCast(code, to: SecStaticCode.self), kSecCSDynamicInformation)
        // The users as XNU's audit_token_to_euid and audit_token_to_ruid take them from a token.
        return CallerFacts(
            effectiveUser: token.val.1, realUser: token.val.3, validity: validity,
            status: (running[kSecCodeInfoStatus as String] as? NSNumber)?.uint32Value ?? 0,
            entitlements: entitlements(token))
    }

    /// Those of `Caller.letsCodeIn` that the kernel holds for the running process; nil if one cannot be asked for.
    private func entitlements(_ token: audit_token_t) -> [String]? {
        guard let task = SecTaskCreateWithAuditToken(nil, token) else { return nil }
        var has: [String] = []
        for name in Caller.letsCodeIn {
            var error: Unmanaged<CFError>?
            let value = SecTaskCopyValueForEntitlement(task, name as CFString, &error)
            if let error {
                error.release()
                return nil
            }
            if value != nil { has.append(name) }
        }
        return has
    }
}
