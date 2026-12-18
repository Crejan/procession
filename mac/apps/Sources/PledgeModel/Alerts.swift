import Foundation
import SocketClient

// What pledge's app tells a person who has not opened it (the record `what-the-mac-apps-gain-for-the-next-candidate`,
// point 4): the states of the VPN that need the person. The words are fixed, with dates only; nothing of what pledge
// says in sentences (`why`, `problem`, `told`), no site, person, identity or path is in them. Approvals, delegations,
// logins and setup questions never notify: pledge has its own window for them, and a notification beside it would be
// a second place to look that a program of the person could imitate.
public enum PledgeAlerts {
    /// How near the end of a certificate that is only being retried is told.
    public static let soon: Int64 = 7 * 86_400

    /// The notifications of the states that are there, in the order of their weight; nil where the state is not known
    /// (pledge is not connected), so that nothing is withdrawn or told then.
    public static func states(_ snapshot: PledgeSnapshot, now: Date) -> [AppAlert]? {
        guard snapshot.link == .connected else { return nil }
        guard let status = snapshot.status else { return nil }
        // No VPN in the bundle: nothing to tell. What pledge keeps of it cannot be read: not known, so not withdrawn.
        guard let vpn = status.vpn else { return [] }
        guard vpn.code == nil else { return nil }
        var alerts: [AppAlert] = []
        if let renewal = vpn.renewal, let alert = certificate(renewal, now: now) { alerts.append(alert) }
        if case .written(_, _, _, let waits, let oldEnds) = vpn.profile, waits {
            let date = oldEnds.flatMap { AlertDate.day(rfc3339: $0.raw) }
            alerts.append(
                AppAlert(
                    kind: "vpn-profile-waits", title: "A renewed VPN profile waits",
                    body: date.map { "Install it in System Settings before \($0)." }
                        ?? "Install it in System Settings before the old certificate ends."))
        }
        return alerts
    }

    private static func certificate(_ renewal: VpnRenewal, now: Date) -> AppAlert? {
        let end = renewal.notAfter.flatMap { AlertDate.epoch(rfc3339: $0.raw) }
        let date = renewal.notAfter.flatMap { AlertDate.day(rfc3339: $0.raw) }
        let ended = end.map { $0 <= Int64(now.timeIntervalSince1970) } ?? false
        switch renewal.state {
        case "expired": return alert("It has ended.")
        case "refused", "unusable": break
        case "retrying":
            guard let end, end - Int64(now.timeIntervalSince1970) <= soon else { return nil }
        default: return nil
        }
        if ended { return alert("It has ended.") }
        return alert(
            date.map { "It ends on \($0) and is not renewed. Ask an administrator." }
                ?? "It is not renewed. Ask an administrator.")
    }

    private static func alert(_ body: String) -> AppAlert {
        AppAlert(kind: "vpn-certificate", title: "VPN certificate", body: body)
    }
}
