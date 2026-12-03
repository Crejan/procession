import Foundation

/// What main.swift starts with. `signingTeam` and `callerIdentifier` are written by the Makefile. Reads the
/// program's own signature; touches the keychain only in `holder`.
func makeStart() -> Start {
    orEnd { () -> Start in
        // A handle in memory stays out of a core file.
        var none = rlimit(rlim_cur: 0, rlim_max: 0)
        guard setrlimit(RLIMIT_CORE, &none) == 0 else { throw SystemError.holder("core files cannot be turned off") }
        let build = try SignedBuild(team: signingTeam)
        let caller = try CallerSignature(team: signingTeam, identifier: callerIdentifier)
        return Start(caller: caller) {
            orEnd { () -> Answering in
                let keychain = try LoginKeychain(build)
                return Holder(signer: SecureEnclaveSigner(), store: KeyStore(keychain))
            }
        }
    }
}

/// What `body` makes; ends the program with status 2 where it cannot.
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
