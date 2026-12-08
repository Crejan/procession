import Foundation
import PledgeModel
import SocketClient

// The setup of a Mac's backup (`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md` and the records that
// correct it). The app asks pledge two things on `control.sock` and preserve one on its socket; it makes no key, shows
// none and hands preserve no value of a target.

/// The site's backup target as pledge keeps it: pledge's strings, raw.
public struct SiteBackup: Equatable, Sendable {
    public let site: Outside
    public let person: Outside
    public let host: Outside
    public let port: Outside
    public let user: Outside
    public let path: Outside
    public let hostKeyFingerprint: Outside
    public let freshWithinHours: Outside
    public let staleAfterHours: Outside

    init(_ data: JSONValue) {
        func text(_ name: String) -> Outside {
            Outside(data[name].string ?? data[name].int.map(String.init) ?? "")
        }
        site = text("site")
        person = text("person")
        host = text("host")
        port = text("port")
        user = text("user")
        path = text("path")
        hostKeyFingerprint = text("host_key_fingerprint")
        freshWithinHours = text("fresh_within_hours")
        staleAfterHours = text("stale_after_hours")
    }
}

/// What pledge says for the first three steps: they ask the person nothing and write nothing.
public enum PledgeSide: Equatable, Sendable {
    /// Step 1 stops: nothing answers, or not this app.
    case noPledge(String)
    /// Step 2 stops.
    case noBackup
    case noTarget(String)
    /// Step 3 stops: pledge holds no key of preserve for this login.
    case noKey(SiteBackup)
    /// pledge holds preserve's key for this login.
    case ready(SiteBackup)
}

/// What `target.from-site` gave.
public enum FromSite: Equatable, Sendable {
    /// preserve made the repository password just now: this is the one time it is outside its file.
    case password(String)
    /// preserve made it at an earlier setup and does not give it again.
    case madeEarlier
    case failed(String)
}

public enum PreserveSetup {
    /// The identifier the bound key is for: preserve's daemon and command line, not the app.
    static let preserve = "de.c-it-work.procession.preserve"

    /// pledge's `control.sock` as pledge's app finds it; `--pledge-socket-dir D` points at another for a hand run
    /// (`--socket-dir` of this app is preserve's).
    public static func pledgeSocket(arguments: [String], environment: [String: String]) -> String {
        var pledges: [String] = []
        if let at = arguments.firstIndex(of: "--pledge-socket-dir"), at + 1 < arguments.count {
            pledges = ["--socket-dir", arguments[at + 1]]
        }
        return PledgeSockets.controlSocket(arguments: pledges, environment: environment)
    }

    public static func pledgeSide(_ control: PledgeControl) -> PledgeSide {
        do {
            _ = try control.call("status")
        } catch PledgeError.notRunning {
            return .noPledge("pledge is not running.")
        } catch {
            return .noPledge("pledge did not answer this app: \(words(error))")
        }
        let target: SiteBackup
        do {
            target = SiteBackup(try control.call("backup.target"))
        } catch PledgeError.refused("no-backup") {
            return .noBackup
        } catch {
            return .noTarget("pledge cannot give the backup target: \(words(error))")
        }
        do {
            let keys = try PledgeKey.list(control.call("keys.list"))
            return holdsKey(keys, for: target) ? .ready(target) : .noKey(target)
        } catch {
            return .noTarget("pledge cannot list its keys: \(words(error))")
        }
    }

    /// Whether one of `keys` is the key preserve logs in with at `target`. pledge makes such a key for its own team
    /// only, so the team of the program is not read here.
    static func holdsKey(_ keys: [PledgeKey], for target: SiteBackup) -> Bool {
        let use = "login \(target.user.raw)@\(target.hostKeyFingerprint.raw)"
        return keys.contains { key in
            let program = key.program?.raw ?? ""
            return key.purpose.raw == "bound" && key.use?.raw == use && program.hasPrefix("signed:")
                && program.hasSuffix(":" + preserve) && !key.ended
        }
    }

    /// Has preserve take the site's target. The connection is closed with the answer, so that nothing of the app
    /// holds the password but the value returned.
    public static func fromSite(socketPath: String) -> FromSite {
        do {
            let connection = try PreserveConnection(socketPath: socketPath)
            connection.listen(event: { _ in }, ended: { _ in })
            defer { connection.close() }
            let answer = try connection.ask("target.from-site", within: PledgeControl.asksThePerson)
            if let password = answer["password"].string { return .password(password) }
            return .madeEarlier
        } catch PreserveError.refused("no-backup", _, _) {
            return .failed("The site states no backup for you.")
        } catch PreserveError.refused("unsupported", _, _) {
            return .failed("pledge does not admit this preserve, or refuses it the target.")
        } catch PreserveError.refused("failed", _, _) {
            return .failed(
                "pledge does not answer or cannot give the target, preserve is not signed as a release, or the "
                    + "repository password cannot be kept. preserve's log has more.")
        } catch let error as PreserveError {
            // An answer that is lost leaves the password in preserve's file.
            return .failed(Words.error(error))
        } catch {
            return .failed("\(error)")
        }
    }

    private static func words(_ error: Error) -> String {
        guard let error = error as? PledgeError else { return "\(error)" }
        switch error {
        case .refused(let code): return Outside(code).shown
        case .dropped: return "it closed the connection"
        case .timedOut: return "it did not answer in time"
        case .notRunning: return "it is not running"
        case .badAnswer(let what): return Outside(what).shown
        case .transport(let failure): return "\(failure)"
        }
    }
}
