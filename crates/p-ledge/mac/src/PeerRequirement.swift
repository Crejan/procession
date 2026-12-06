// The two code signing requirements on the connection between pledge and its key holder (ADR
// mac-holder-binds-each-request-to-pledge, "What identifies pledge" and "pledge's side"). Each side hands its own to
// XPC, which then delivers only what a sender satisfying it sent. The test tool, in pledge's place, hands over the
// second.

enum PeerRequirement {
    /// The entitlements that let code into a program.
    static let letsCodeIn = [
        "com.apple.security.get-task-allow",
        "com.apple.security.cs.disable-library-validation",
        "com.apple.security.cs.allow-dyld-environment-variables",
    ]

    private static let identifierBytes = Set("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.-".utf8)

    /// A code signing identifier as a build may name it: nothing that could end the string in a requirement.
    static func isIdentifier(_ identifier: String) -> Bool {
        !identifier.isEmpty && identifier.utf8.allSatisfy { identifierBytes.contains($0) }
    }

    /// What the holder requires of a sender: pledge, signed by `team` under `identifier`, with nothing that lets code
    /// in.
    static func onPledge(team: String, identifier: String) -> String {
        signed(team, identifier) + letsCodeIn.map { " and !(entitlement[\"\($0)\"] exists)" }.joined()
    }

    /// What pledge requires of the holder.
    static func onHolder(team: String, identifier: String) -> String { signed(team, identifier) }

    /// Signed with a Developer ID Application certificate of `team` under `identifier`. Both are checked before:
    /// `BuildSignature.isTeam` and `isIdentifier`.
    private static func signed(_ team: String, _ identifier: String) -> String {
        BuildSignature.requirement(team) + " and identifier \"\(identifier)\""
    }
}
