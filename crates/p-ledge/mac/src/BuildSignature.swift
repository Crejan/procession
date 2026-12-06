// What a build must be signed with before it makes or uses a key (ADR mac-holder-binds-each-request-to-pledge, "The
// bundle and its profile"). real/OwnSignature.swift reads it, this judges it.

/// The value of one entitlement, as far as this holder compares one.
enum Entitlement: Equatable {
    case text(String)
    case texts([String])
    /// Anything else: equal to no value the holder wants.
    case other
}

/// What the system says of the running program's signature.
struct CodeFacts {
    /// The program's code satisfies `BuildSignature.requirement` of the team.
    var satisfies: Bool
    /// `kSecCodeInfoFlags`.
    var flags: UInt32
    /// `kSecCodeInfoStatus`.
    var status: UInt32
    /// The code signing identifier; nil if it could not be read.
    var identifier: String?
    /// Its entitlements by name; nil if they could not be read.
    var entitlements: [String: Entitlement]?
}

enum BuildSignature {
    static let adhoc: UInt32 = 0x2
    static let hardenedRuntime: UInt32 = 0x1_0000
    static let valid: UInt32 = 0x1
    static let debugged: UInt32 = 0x1000_0000

    /// A team identifier: ten capital letters or digits.
    static func isTeam(_ team: String) -> Bool {
        team.utf8.count == 10 && team.utf8.allSatisfy { (0x30...0x39).contains($0) || (0x41...0x5a).contains($0) }
    }

    /// Signed with a Developer ID Application certificate of `team`.
    static func requirement(_ team: String) -> String {
        "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
            + " and certificate leaf[subject.OU] = \"\(team)\""
    }

    /// The keychain access group of the holder of `team` signed under `identifier`; its application identifier too.
    static func group(team: String, identifier: String) -> String { "\(team).\(identifier)" }

    /// The entitlements of a build, each with its value: these and no other.
    static func entitlements(team: String, identifier: String) -> [String: Entitlement] {
        let group = group(team: team, identifier: identifier)
        return [
            "com.apple.application-identifier": .text(group),
            "com.apple.developer.team-identifier": .text(team),
            "keychain-access-groups": .texts([group]),
        ]
    }

    /// Why a build for `team` with `facts` may make and use no key; nil if it may.
    static func refusal(_ facts: CodeFacts, team: String) -> String? {
        if !facts.satisfies || facts.flags & adhoc != 0 { return "it is not signed with the developer identity it was built for" }
        if facts.flags & hardenedRuntime == 0 { return "it is signed without the hardened runtime" }
        if facts.status & valid == 0 { return "the system no longer holds its signature valid" }
        if facts.status & debugged != 0 { return "it runs under a debugger" }
        guard let identifier = facts.identifier, PeerRequirement.isIdentifier(identifier) else {
            return "its identifier does not read"
        }
        guard let found = facts.entitlements else { return "its entitlements do not read" }
        let letIn = found.keys.filter { PeerRequirement.letsCodeIn.contains($0) }
        if !letIn.isEmpty { return "it has entitlements that let code in: \(letIn.sorted().joined(separator: ", "))" }
        let wanted = entitlements(team: team, identifier: identifier)
        let more = found.keys.filter { wanted[$0] == nil }
        if !more.isEmpty { return "it has entitlements it needs none of: \(more.sorted().joined(separator: ", "))" }
        for name in wanted.keys.sorted() {
            guard let value = found[name] else { return "it lacks the entitlement \(name)" }
            if value != wanted[name] { return "its entitlement \(name) has another value than its identifier gives" }
        }
        return nil
    }
}
