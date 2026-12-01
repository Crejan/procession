import Foundation

/// What main.swift serves with. `signingTeam` is written by the Makefile.
func makeHolder() -> Answering {
    do {
        // A handle in memory stays out of a core file.
        var none = rlimit(rlim_cur: 0, rlim_max: 0)
        guard setrlimit(RLIMIT_CORE, &none) == 0 else { throw SystemError.holder("core files cannot be turned off") }
        let keychain = try LoginKeychain(SignedBuild(team: signingTeam))
        return Holder(signer: SecureEnclaveSigner(), store: KeyStore(keychain))
    } catch let refused as SignedBuild.Refused {
        Log.line("this build makes and uses no key: \(refused.why)")
    } catch let error as SystemError {
        Log.line("cannot start: \(error.domain) \(error.code): \(error.text)")
    } catch {
        Log.line("cannot start")
    }
    exit(2)
}
