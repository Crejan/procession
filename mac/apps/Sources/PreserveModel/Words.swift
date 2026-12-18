import SocketClient

/// The app's own words for preserve's codes, for a Mac. preserve's socket carries codes and no sentences; a code this
/// app does not know is shown as the code itself.
public enum Words {
    private static func word(_ code: String, _ known: [String: String]) -> String {
        known[code] ?? Escaped(code).shown
    }

    /// What to do where preserve, or its helper, may not read the person's files.
    public static let fileAccess =
        "preserve may not read all of your files. Open System Settings, Privacy & Security, Full Disk Access and allow "
        + "the program /usr/local/bin/preserve."
    public static let fileAccessUnknown = "Whether preserve may read all of your files could not be told."
    public static let notRunning = "preserve is not running"
    public static let nothingDeclared = "Nothing is set to be backed up."

    public static func error(_ error: PreserveError) -> String {
        switch error {
        case .notRunning: return notRunning + "."
        case .dropped: return "preserve closed the connection."
        case .timedOut: return "preserve did not answer in time."
        case .badAnswer(let what): return "preserve answered in a way this app does not know: \(Escaped(what).shown)."
        case .transport(let failure): return "The connection to preserve failed: \(failure)."
        case .refused(let code, let reason, _): return refusal(code, reason)
        case .refusedAt(let code, let reason, let line, let member):
            return refusal(code, reason, line: line, member: member)
        }
    }

    private static func refusal(_ code: String, _ reason: String?, line: Int64? = nil, member: String? = nil) -> String {
        if reason == "excludes-line", let line { return "Line \(line) cannot be used in the list of what is left out." }
        if reason == "out-of-bounds" {
            return member == "lines"
                ? "The list is too long: at most 64 KiB." : "A folder to back up has to be inside your home folder."
        }
        if let reason {
            let known = [
                "set-in-file": "This is set in your p-reserve.toml, so it cannot be changed here.",
                "changed": "It was changed in the meantime, by you or another program. What is shown now is the present state: repeat the change if you still want it.",
                "exists": "There is a source of that name already.",
                "not-a-directory": "That is not a folder that preserve may read.",
                "overlaps": "That folder lies inside, or around, a folder that is backed up already.",
                "always-left-out": "preserve never backs up its own files or pledge's.",
                "last-source": "The last source cannot be removed: something has to be backed up.",
                "too-many": "There are as many sources as there may be.",
                "name": "The name of a source is lower-case letters, digits, dots, underscores and hyphens.",
                "path": "The folder's path is not one that preserve takes.",
                "write": "preserve could not write it. Nothing was changed.",
                "declined": "You, or an app of yours, declined the question, or macOS could not ask it.",
                "timed-out": "The question was not answered in time.",
                "destination-exists": "There is something at that place already: a restore never overwrites.",
                "one-path": "preserve restores one item at a time.",
                "no-retention": "No rule says how long snapshots are kept, so nothing is removed.",
                "no-pair": "No source is paired with this target, so there is nothing to test.",
                "too-many-requests": "Too many requests are waiting.",
                "too-many-connections": "Too many programs are connected to preserve.",
                "too-many-subscriptions": "Too many subscriptions on one connection.",
                "wrong-version": "This app and this preserve do not speak the same version.",
                "cursor": "The list has changed: open it again.",
                "topic": "This preserve does not report that.",
            ]
            if let words = known[reason] { return words }
        }
        let words = word(
            code,
            [
                "no-repository": "There is no repository at the target.",
                "locked": "Another operation holds the repository.",
                "wrong-password": "The repository refused the password.",
                "timed-out": "It took too long and was stopped.",
                "failed": "It failed. preserve's log has more.",
                "bad-request": "preserve did not understand the request.",
                "unsupported": "This preserve does not do that.",
                "not-found": "preserve does not have it.",
                "busy": "Another job holds the repository.",
                "too-large": "The request was too large.",
                "refused": "preserve refused.",
                "no-backup": "pledge keeps no backup target from the site.",
                "shutting-down": "preserve is ending.",
            ])
        return reason.map { "\(words) (\(Escaped($0).shown))" } ?? words
    }

    public static func request(_ type: String) -> String {
        word(
            type,
            [
                "backup": "Back up", "reprovision": "Make the repository", "cancel": "Cancel", "prune": "Prune",
                "check": "Check", "verify": "Test a restore", "decline": "Decline",
                "sources.add": "Add the folder", "sources.remove": "Remove the source",
                "sources.reset": "Back up your home folder", "excludes.set": "Save what is left out",
                "excludes.reset": "Use the standard list",
            ])
    }

    /// The menu bar's line, by `health`'s exit code.
    public static func overall(_ exitCode: Int64) -> String {
        switch exitCode {
        case 0: return "Backups are in order"
        case 1: return "Backups need a look"
        case 2: return "Backups are critical"
        default: return "preserve cannot say how the backups stand"
        }
    }

    public static func level(_ level: String) -> String {
        word(level, ["ok": "In order", "warning": "Warning", "critical": "Critical"])
    }

    public static func freshness(_ band: String) -> String {
        word(
            band,
            [
                "pending": "No backup yet", "fresh": "Up to date", "overdue": "Overdue",
                "stale": "Out of date",
            ])
    }

    public static func outcome(_ outcome: String) -> String {
        word(
            outcome,
            [
                "ok": "Done", "incomplete": "Done, with files left out", "deferred": "Put off",
                "no-repository": "No repository at the target", "locked": "The repository was held",
                "wrong-password": "The repository refused the password", "timed-out": "Stopped: it took too long",
                "not-run": "Not run", "failed": "Failed", "cancelled": "Cancelled",
            ])
    }

    /// Why a job or a run ended as it did.
    public static func cause(_ cause: String) -> String {
        switch cause {
        case "no-file-access", "helper-needs-file-access": return fileAccess
        default: break
        }
        let known = [
            "interrupted": "It began and never ended.",
            "helper-unreachable": "preserve's snapshot helper did not answer.",
            "helper-refused": "preserve's snapshot helper refused.",
            "no-backup": "pledge keeps no backup target from the site.",
            "unavailable": "pledge could not give the backup target.",
            "refused": "pledge does not give this preserve the backup target.",
            "pledge-unreachable": "pledge did not answer.",
            "own-signature": "This preserve is not signed as a release, so it did not ask pledge.",
            "excludes-refused": "Your ~/.backup_excludes cannot be used, so nothing was stored.",
            "check-failed": "The last check of the repository failed.",
            "not-sound": "The repository is not sound.",
            "no-snapshot": "There is no snapshot to test.",
            "mismatch": "What was read back does not match.",
            "unreadable": "The snapshot could not be read back.",
            "nothing-to-compare": "There was nothing to compare with.",
            "source-changed": "The files changed since the snapshot.",
            "no-test": "No test is set for this source.",
        ]
        if let words = known[cause] { return words }
        if let words = holds[cause] { return words }
        return outcome(cause)
    }

    private static let holds = [
        "offline": "Waiting: no network",
        "network-unknown": "Waiting: the network cannot be told",
        "on-battery": "Waiting: on battery",
        "power-unknown": "Waiting: the power source cannot be told",
        "target-unreachable": "Waiting: the target does not answer",
        "target-unknown": "Waiting: the target cannot be asked",
        "not-idle": "Waiting for a quiet moment",
        "idle-unknown": "Waiting: whether you are away cannot be told",
        "busy": "Waiting: another job holds the repository",
    ]

    public static func hold(_ hold: String) -> String { word(hold, holds) }

    /// `held` is what the pair's last snapshot holds, for the reasons that name its counts.
    public static func reason(_ reason: PreserveReason, held: PreserveLastSnapshot? = nil) -> String {
        let detail = reason.detail ?? ""
        switch reason.word {
        case "empty-snapshot": return "The last backup holds no files. Check what is left out."
        case "snapshot-shrank":
            guard let held, let before = held.previousFiles else {
                return "The last backup holds far fewer files than the one before."
            }
            return "The last backup holds far fewer files than the one before (\(held.files), before \(before))."
        case "last-run": return "The last run: \(outcome(detail))"
        case "cause": return cause(detail)
        case "unreadable": return "Files that could not be read: \(Escaped(detail).shown)"
        default:
            return word(
                reason.word,
                [
                    "overdue": "The last backup is overdue.",
                    "stale": "The last backup is too old.",
                    "interrupted": "The last run began and never ended.",
                    "never-run": "It has never run.",
                    "limits-unknown": "How old a backup may be is not known from the site.",
                ])
        }
    }

    /// Where a part of what is backed up comes from.
    public static func sourcesFrom(_ from: String) -> String {
        word(
            from,
            [
                "default": "Your home folder, as it is backed up unless you choose otherwise.",
                "person": "The folders you chose.",
                "file": "Set in your p-reserve.toml. Change it there and start preserve again.",
            ])
    }

    public static func excludesFrom(_ from: String) -> String {
        word(from, ["default": "The standard list.", "person": "Your own list, in ~/.backup_excludes."])
    }

    /// Why the person's own list cannot be used, from the daemon's codes: never a line of the file.
    public static func excludesRefusal(_ refused: PreserveSettings.Excludes.Refusal) -> String {
        let why = word(
            refused.reason,
            [
                "link": "the file is a link", "unreadable": "it cannot be read",
                "not-a-file": "it is not a regular file", "other-owner": "another account owns it",
                "writable": "others can write to it", "too-large": "it is larger than 64 KiB",
                "not-utf8": "it is not text in UTF-8", "takes-back": "it starts with !, and nothing is taken back in",
                "control-character": "it holds a control character", "trailing-backslash": "it ends in a backslash",
                "open-class": "it has a [ that is never closed", "open-group": "it has a { that is never closed",
                "double-star": "it has ** inside a name",
            ])
        let place = refused.line.map { "Line \($0) cannot be used: " } ?? "The file cannot be used: "
        return place + why + ". Nothing is backed up until it is mended."
    }

    public static func targetReason(_ reason: String) -> String {
        word(
            reason,
            [
                "prune-failed": "The last removal of old snapshots failed.",
                "check-failed": "The last check of the repository failed.",
                "verify-failed": "The last restore test failed.",
            ])
    }

    public static func jobKind(_ kind: String) -> String {
        word(
            kind,
            [
                "backup": "backup", "reprovision": "making of the repository", "restore": "restore",
                "prune": "removal of old snapshots", "check": "check", "verify": "restore test",
            ])
    }

    public static func jobState(_ state: String) -> String {
        word(state, ["queued": "Waiting", "running": "Running", "cancelling": "Stopping", "finished": "Finished"])
    }

    /// How a finished job ended, in one line.
    public static func ending(_ job: PreserveJob) -> String {
        let ended = outcome(job.outcome ?? "?")
        if job.cancelLate { return "Too late to stop: it finished with \(ended)" }
        return ended
    }

    public static func repository(_ found: String) -> String {
        word(found, ["initialised": "The repository was made.", "exists": "The repository was there."])
    }

    public static func testResult(_ result: String) -> String {
        word(result, ["verified": "Verified", "skipped": "Skipped", "failed": "Failed", "ok": "Done"])
    }

    public static func asks(_ what: String) -> String {
        word(what, ["browse": "to read the contents of a backup"])
    }

    /// The end of the first backup of a new Mac that gave no cause: preserve's socket says no more than that it failed.
    public static let firstBackupFailed =
        "The backup could not reach the site's server. A new Mac's key is installed by the site after enrolment: until "
        + "then the login is refused."
}
