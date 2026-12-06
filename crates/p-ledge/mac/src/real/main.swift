// The key holder: a launch agent of the person's GUI session in an app-like layout with a provisioning profile, which
// launchd starts with one argument (ADR mac-holder-binds-each-request-to-pledge). It reads no setting and no variable
// of its surroundings. `signingTeam` and `callerIdentifier` are written by the Makefile.

import Foundation

if let identifier = SignedBuild.ownIdentifier() { Log.unified = SystemLog.writer(identifier) }

/// What `body` makes; ends the program with status 2 where it cannot: nothing is registered then, and nothing of the
/// keychain touched.
private func orEnd<T>(_ body: () throws -> T) -> T {
    do {
        return try body()
    } catch let refused as SignedBuild.Refused {
        Log.line("this build makes and uses no key: \(refused.why)")
    } catch let error as SystemError {
        Log.line("cannot start: \(error.domain) \(error.code): \(error.text)")
    } catch {
        Log.line("cannot start")
    }
    exit(2)
}

let build = orEnd { () -> SignedBuild in
    // A handle in memory stays out of a core file.
    var none = rlimit(rlim_cur: 0, rlim_max: 0)
    guard setrlimit(RLIMIT_CORE, &none) == 0 else { throw SystemError.holder("core files cannot be turned off") }
    let build = try SignedBuild(team: signingTeam)
    guard PeerRequirement.isIdentifier(callerIdentifier) else { throw SignedBuild.Refused(why: "it was built for no caller") }
    return build
}

guard let role = Role(arguments: CommandLine.arguments) else {
    Log.line("takes one argument, asking or automatic: its launch agent gives it")
    exit(2)
}

XpcService.serve(
    role.service(build.identifier),
    requirement: PeerRequirement.onPledge(team: build.team, identifier: callerIdentifier),
    holder: Holder(signer: SecureEnclaveSigner(), store: KeyStore(GroupKeychain(build))))
