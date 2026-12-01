// What a build must be signed with before it makes or uses a key (ADR
// mac-key-handles-and-the-identity-on-the-same-mac). real/OwnSignature.swift reads it, this judges it.

/// What the system says of the running program's signature.
struct CodeFacts {
    /// The program's code satisfies `BuildSignature.requirement` of the team.
    var satisfies: Bool
    /// `kSecCodeInfoFlags`.
    var flags: UInt32
    /// `kSecCodeInfoStatus`.
    var status: UInt32
    /// The names of its entitlements; nil if they could not be read.
    var entitlements: [String]?
}

enum BuildSignature {
    private static let adhoc: UInt32 = 0x2
    private static let hardenedRuntime: UInt32 = 0x1_0000
    private static let valid: UInt32 = 0x1
    private static let debugged: UInt32 = 0x1000_0000

    /// A team identifier: ten capital letters or digits.
    static func isTeam(_ team: String) -> Bool {
        team.utf8.count == 10 && team.utf8.allSatisfy { (0x30...0x39).contains($0) || (0x41...0x5a).contains($0) }
    }

    /// Signed with a Developer ID Application certificate of `team`.
    static func requirement(_ team: String) -> String {
        "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
            + " and certificate leaf[subject.OU] = \"\(team)\""
    }

    /// Why a build with `facts` may make and use no key; nil if it may.
    static func refusal(_ facts: CodeFacts) -> String? {
        if !facts.satisfies || facts.flags & adhoc != 0 { return "it is not signed with the developer identity it was built for" }
        if facts.flags & hardenedRuntime == 0 { return "it is signed without the hardened runtime" }
        if facts.status & valid == 0 { return "the system no longer holds its signature valid" }
        if facts.status & debugged != 0 { return "it runs under a debugger" }
        // None is needed. Some would let a library or a debugger in.
        guard let entitlements = facts.entitlements else { return "its entitlements do not read" }
        if !entitlements.isEmpty { return "it has entitlements: \(entitlements.sorted().joined(separator: ", "))" }
        return nil
    }
}
