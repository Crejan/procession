import Foundation
import SocketClient

// What preserve's app tells a person who has not opened it (the record `what-the-mac-apps-gain-for-the-next-candidate`,
// point 4): a backup that has stopped, one that fails, a cause only the person can fix, a backup of nothing, and the
// first backup. The words are fixed per kind, with a number of days and a date only: no path, no name of a source, a
// target, a site or a host, nothing of a daemon's free text. The questions macOS asks are macOS's own, and a job's
// progress is no notification (the app shows it); a shrunken snapshot is shown in the window and not told.
public enum PreserveAlerts {
    /// The outcomes of a run that failed. A run that was cancelled, put off or left files out is no failure.
    static let failures: Set<String> = ["failed", "timed-out", "wrong-password", "no-repository", "locked"]

    /// The notifications of the states that are there, in the order of their weight; nil where the state is not
    /// known (preserve is not connected), so that nothing is withdrawn or told then.
    public static func states(_ state: PreserveState, now: Date) -> [AppAlert]? {
        guard state.link == .connected, let pairs = state.status?.pairs else { return nil }
        var alerts: [AppAlert] = []
        let stale = pairs.filter { $0.freshness == "stale" }
        if !stale.isEmpty { alerts.append(noBackup(stale, now: now)) }
        if pairs.contains(where: { $0.freshness == "overdue" && failures.contains($0.lastOutcome ?? "") }) {
            alerts.append(
                AppAlert(
                    kind: "preserve-failing", title: "Backups are failing",
                    body: "The last backups did not complete. Open preserve to see why."))
        }
        func cause(_ code: String) -> Bool {
            pairs.contains { $0.reasons.contains { $0.word == "cause" && $0.detail == code } }
        }
        if cause("no-file-access") {
            alerts.append(
                AppAlert(
                    kind: "preserve-no-file-access", title: "Backup needs your attention",
                    body: "preserve cannot read your files."))
        }
        if cause("excludes-refused") {
            alerts.append(
                AppAlert(
                    kind: "preserve-excludes-refused", title: "Backup needs your attention",
                    body: "Your list of what is left out cannot be used."))
        }
        if pairs.contains(where: { $0.reasons.contains { $0.word == "empty-snapshot" } }) {
            alerts.append(
                AppAlert(
                    kind: "preserve-empty-snapshot", title: "The last backup holds no files",
                    body: "Check what is left out."))
        }
        return alerts
    }

    /// The first success of a pair, seen between two states of one connection: an event and no state, told once.
    /// Nothing is told for a pair that is new, and none where the state before has no status.
    public static func events(from before: PreserveState, to after: PreserveState) -> [AppAlert] {
        guard before.link == .connected, after.link == .connected,
            let was = before.status?.pairs, let now = after.status?.pairs
        else { return [] }
        let first = now.contains { pair in
            pair.lastSuccess != nil && was.contains { $0.pair == pair.pair && $0.lastSuccess == nil }
        }
        return first
            ? [AppAlert(kind: "preserve-first-backup", title: "First backup done", body: "Your Mac is backed up.")] : []
    }

    private static func noBackup(_ stale: [PreservePairHealth], now: Date) -> AppAlert {
        let kind = "preserve-stale"
        // The pair that has been without a backup the longest names the days and the date.
        let seen = stale.compactMap(\.lastSuccess)
        guard seen.count == stale.count, let oldest = seen.min() else {
            return AppAlert(
                kind: kind, title: "No backup yet", body: "Your Mac's backup has not completed yet.")
        }
        let days = max(1, (Int64(now.timeIntervalSince1970) - oldest) / 86_400)
        return AppAlert(
            kind: kind, title: "No backup for \(days) \(days == 1 ? "day" : "days")",
            body: "Your Mac's backup has not completed since \(AlertDate.day(epoch: oldest)).")
    }
}
