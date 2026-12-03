// Who the holder answers (ADR mac-holder-answers-only-an-allowed-caller): pledge, and no list that grows.
// real/CallerSignature.swift reads the connecting process through its audit token, this judges what it read.

import Foundation

/// Whether the process that made a connection is answered.
protocol CallerCheck {
    /// Why the process at the other end of `connection` is not answered; nil if it is.
    func refusal(_ connection: Int32) -> String?
}

/// What the system says of the process that the audit token of a connection names.
struct CallerFacts {
    var effectiveUser: uid_t
    var realUser: uid_t
    /// What checking its running code against `Caller.requirement` gave; 0: the code satisfies it.
    var validity: Int32
    /// `kSecCodeInfoStatus`, of the running process.
    var status: UInt32
    /// Which of `Caller.letsCodeIn` it has; nil if they could not be read.
    var entitlements: [String]?
}

enum Caller {
    /// The entitlements that let code into a program.
    static let letsCodeIn = [
        "com.apple.security.get-task-allow",
        "com.apple.security.cs.disable-library-validation",
        "com.apple.security.cs.allow-dyld-environment-variables",
    ]

    private static let identifierBytes = Set("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.-".utf8)

    /// A code signing identifier as a build may name it: nothing that could end the string in the requirement.
    static func isIdentifier(_ identifier: String) -> Bool {
        !identifier.isEmpty && identifier.utf8.allSatisfy { identifierBytes.contains($0) }
    }

    /// pledge: signed with a Developer ID Application certificate of `team` under `identifier`.
    static func requirement(team: String, identifier: String) -> String {
        BuildSignature.requirement(team) + " and identifier \"\(identifier)\""
    }

    /// Why a caller with `facts` is not answered by a holder that runs as these users; nil if it is.
    static func refusal(_ facts: CallerFacts, effectiveUser: uid_t, realUser: uid_t) -> String? {
        if facts.effectiveUser != effectiveUser || facts.realUser != realUser { return "it runs as another user" }
        if facts.validity != 0 { return "it is not signed as pledge of the holder's team: status \(facts.validity)" }
        if facts.status & BuildSignature.valid == 0 { return "the system does not hold its signature valid" }
        if facts.status & BuildSignature.adhoc != 0 { return "it is signed ad hoc" }
        if facts.status & BuildSignature.hardenedRuntime == 0 { return "it runs without the hardened runtime" }
        if facts.status & BuildSignature.debugged != 0 { return "it runs under a debugger" }
        guard let entitlements = facts.entitlements else { return "its entitlements do not read" }
        let found = entitlements.filter { letsCodeIn.contains($0) }
        if !found.isEmpty { return "it has entitlements that let code in: \(found.sorted().joined(separator: ", "))" }
        return nil
    }
}
