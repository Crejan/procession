import Foundation
import SocketClient

/// The app's words for the codes and values of `control.sock` (requirement 3 of the apps' record: the daemon sends
/// codes, the front end words them).
public enum Words {
    /// `approved` in the record means a signature, not a deed (`p-ledge`'s SPEC, section 6).
    public static let recordLegend =
        "\u{201C}approved\u{201D} means this machine signed, not that the action was done: what ran is in the service's own log."

    public static func presence(_ by: PresenceBy) -> String {
        switch by {
        case .key: return "the key asks you at each use"
        case .pledge: return "pledge asks you before each use"
        case .nobody: return "used without asking"
        case .other(let word): return Outside.escape(word)
        }
    }

    public static func standing(_ standing: ProgramStanding) -> String {
        switch standing {
        case .admitted: return "admitted"
        case .blocked: return "blocked"
        case .other(let word): return Outside.escape(word)
        }
    }

    public static func state(_ state: DelegationState) -> String {
        switch state {
        case .active: return "active"
        case .ended: return "ended"
        case .withdrawn: return "withdrawn"
        case .other(let word): return Outside.escape(word)
        }
    }

    public static func down(_ error: PledgeError) -> String {
        switch error {
        case .notRunning:
            return "pledge is not running: nothing answers on its control socket."
        case .dropped:
            return "pledge closed the connection without an answer. A release's pledge answers only the app signed for it; else pledge has just ended."
        case .refused(let word):
            return "pledge refused: \(code(word))"
        case .timedOut:
            return "pledge did not answer in time."
        case .badAnswer(let what):
            return "This app cannot read what pledge answered (\(Outside.escape(what))). The app and pledge may be of different releases."
        case .transport(.pathTooLong):
            return "The path of pledge's control socket is too long for a socket."
        case .transport(let failure):
            return "pledge's control socket cannot be used (\(failure))."
        }
    }

    /// Why an action did not happen, or may not have.
    public static func failed(_ action: PledgeAction, _ error: PledgeError) -> String {
        let why: String
        switch error {
        case .refused(let word): why = action.refusal(word) ?? code(word)
        // The command was sent: whether it took effect is not known.
        case .timedOut, .dropped: why = "no answer came: look at the list to see whether it was done"
        default: why = down(error)
        }
        return "\(action.words): \(why)"
    }

    public static func code(_ code: String) -> String {
        switch code {
        case "presence-denied": return "declined, or nobody answered in time"
        case "unavailable": return "pledge cannot do it now: it cannot ask you, or could not write it down"
        case "refused": return "a rule of pledge says no"
        case "not-found": return "pledge knows no such thing any more"
        case "already-exists": return "it exists already"
        case "unknown-command": return "this pledge does not know the command"
        case "bad-arguments": return "pledge did not take what the app sent"
        case "broker-unavailable": return "the broker cannot be reached: try again"
        case "broker-refused": return "the broker refused it"
        default: return Outside.escape(code)
        }
    }
}
