import Foundation
import SocketClient
#if canImport(Darwin)
import Darwin
#else
import Glibc
#endif

// The VPN row of pledge's app (the record `what-the-mac-apps-gain-for-the-next-candidate`, point 1). What pledge says
// is codes and values; the words are this file's (requirement 3 of the apps' record). The sentences `why`, `problem` and
// `told`, which are for pledge's terminal, are never read here, and no path of a file pledge wrote is shown
// (requirement 10).

private func outside(_ value: JSONValue) -> Outside? { value.string.map(Outside.init) }

/// What `keys.list` says of the VPN key, in `vpn`; absent where pledge holds none.
public struct VpnKey: Equatable, Sendable {
    public let usable: Bool
    /// pledge keeps a certificate for this key.
    public let certificate: Bool
    public let notAfter: Outside?
    /// Where the key cannot be used: `bad-vpn-key` for the key, `unavailable` for what pledge keeps of the VPN.
    public let code: String?

    public init?(_ value: JSONValue) {
        guard !value.isNull else { return nil }
        usable = value["usable"].bool ?? false
        certificate = value["certificate"].bool ?? false
        notAfter = outside(value["not_after"])
        code = value["code"].string
    }
}

/// The profile pledge wrote for the certificate it holds.
public enum VpnProfile: Equatable, Sendable {
    /// None written: no certificate yet, a certificate no profile was written for, or this is no Mac.
    case none
    /// `oldEnds` is where a renewed profile waits: the end of the certificate the installed profile was written for.
    case written(written: Outside, certificateFrom: Outside, identities: [Outside], waits: Bool, oldEnds: Outside?)
    /// What pledge keeps of the profile cannot be read.
    case unreadable(code: String)

    init(_ value: JSONValue) {
        if value.isNull {
            self = .none
        } else if value["problem"].string != nil || value["code"].string != nil {
            self = .unreadable(code: value["code"].string ?? "unavailable")
        } else {
            self = .written(
                written: outside(value["written"]) ?? Outside("?"),
                certificateFrom: outside(value["certificate_from"]) ?? Outside("?"),
                identities: (value["identities"].array ?? []).compactMap(outside),
                waits: value["waits"].bool ?? false,
                oldEnds: outside(value["old_ends"]))
        }
    }
}

/// How the renewal of the certificate stands: `scheduled`, `due`, `retrying`, `refused`, `unusable` or `expired`, and
/// the code of why where it is not `scheduled`. A state this app does not know is kept as it came.
public struct VpnRenewal: Equatable, Sendable {
    public let state: String
    public let cause: String?
    public let due: Outside?
    public let notAfter: Outside?

    init?(_ value: JSONValue) {
        guard let state = value["state"].string else { return nil }
        self.state = state
        cause = value["cause"].string
        due = outside(value["due"])
        notAfter = outside(value["not_after"])
    }
}

/// `status.vpn`: what pledge was set up for and keeps of it; `null` there where the bundle names no VPN.
public struct VpnStatus: Equatable, Sendable {
    /// Nil where what pledge keeps of the VPN cannot be read.
    public let site: Outside?
    public let writesProfiles: Bool
    public let profile: VpnProfile
    public let renewal: VpnRenewal?
    /// `unavailable` where what pledge keeps of the VPN cannot be read.
    public let code: String?

    public init?(_ value: JSONValue) {
        guard !value.isNull else { return nil }
        site = outside(value["site"])
        writesProfiles = value["writes_profiles"].bool ?? false
        profile = VpnProfile(value["profile"])
        renewal = VpnRenewal(value["renewal"])
        code = value["code"].string ?? (value["problem"].string == nil ? nil : "unavailable")
    }
}

/// What the app was told by its own last call, which no later state says: the app holds it until the next call.
public enum VpnAfter: Equatable, Sendable {
    /// After `vpn.certificate` or `vpn.profile`: whether the system listed the profile and trusts the site's root.
    case handedOver(opened: Bool, trusted: Bool)
    /// After `vpn.retire`: nothing of the VPN is left to show but this.
    case retired(site: Outside?)
}

/// What a button of the row does.
public enum VpnButton: Equatable, Sendable {
    case retire
    case takeCertificate
    case openProfile

    public var label: String {
        switch self {
        case .retire: return "Retire VPN key..."
        case .takeCertificate: return "Take certificate file..."
        case .openProfile: return "Open profile"
        }
    }
}

/// The row "VPN" of the keys pane: its lines and the one button that goes with the state. `canRetire` is the row's menu:
/// "Retire VPN key..." stands there in every state with a key.
public struct VpnRow: Equatable, Sendable {
    public let lines: [String]
    public let button: VpnButton?
    public let canRetire: Bool

    /// Nil where pledge was set up with no VPN: no row.
    public static func of(key: VpnKey?, status: VpnStatus?, after: VpnAfter?) -> VpnRow? {
        if key == nil && status == nil {
            guard case .retired(let site)? = after else { return nil }
            var lines = ["The VPN key is retired."]
            if let site {
                lines.append("Remove the profile \(VpnWords.profileName(site)) in System Settings.")
            }
            lines.append("Ask an administrator for a new setup.")
            return VpnRow(lines: lines, button: nil, canRetire: false)
        }
        guard let key else {
            return VpnRow(
                lines: ["pledge holds no VPN key. Ask an administrator for a new setup."], button: nil, canRetire: false)
        }
        guard key.usable else {
            return VpnRow(
                lines: ["The VPN key cannot be used (\(VpnWords.keyCode(key.code)))."], button: .retire, canRetire: true)
        }
        var lines: [String] = []
        var button: VpnButton?
        if let code = status?.code {
            lines.append("What pledge keeps of the VPN cannot be read (\(VpnWords.keyCode(code))).")
            return VpnRow(lines: lines, button: .retire, canRetire: true)
        }
        if !key.certificate {
            lines.append("Waiting for the VPN certificate from an administrator. The request went with the enrolment.")
            button = .takeCertificate
        } else {
            lines.append("Certificate until \(key.notAfter?.shown ?? "?").")
            switch status?.profile ?? VpnProfile.none {
            case .none:
                lines.append(
                    status?.writesProfiles == false
                        ? "This machine writes no profile." : "No profile is written.")
                button = .takeCertificate
            case .written(let written, _, let identities, let waits, let oldEnds):
                if waits {
                    lines.append(
                        "A renewed profile waits. Install it in System Settings before "
                            + (oldEnds.map { "the old certificate ends on \($0.shown)." } ?? "the old certificate ends."))
                } else {
                    let names = identities.map { $0.shown }.joined(separator: ", ")
                    lines.append("Profile written \(written.shown) for \(names). It is installed in System Settings.")
                }
                button = .openProfile
            case .unreadable(let code):
                lines.append("What pledge keeps of the profile cannot be read (\(VpnWords.keyCode(code))).")
                button = .takeCertificate
            }
        }
        if case .handedOver(let opened, let trusted)? = after {
            if !trusted { lines.append("The site's root is not trusted for the VPN yet. Open the profile to be asked again.") }
            if !opened { lines.append("System Settings did not list the profile. Open it again.") }
            if !trusted || !opened, case .written? = status?.profile { button = .openProfile }
        }
        if let renewal = status?.renewal {
            lines.append(contentsOf: VpnWords.renewal(renewal))
            // A certificate that has ended is not opened or taken again: a new setup is what is left.
            if renewal.state == "expired" { button = nil }
        }
        return VpnRow(lines: lines, button: button, canRetire: true)
    }
}

/// The words for the codes of the VPN.
public enum VpnWords {
    /// The profile pledge writes is named for the site.
    public static func profileName(_ site: Outside) -> String { "\u{201C}\(site.shown) VPN\u{201D}" }

    public static func keyCode(_ code: String?) -> String {
        switch code {
        case "bad-vpn-key": return "the key file is not one pledge can use"
        case "unavailable": return "pledge cannot read what it keeps of the VPN"
        case let other?: return Outside.escape(other)
        case nil: return "no reason given"
        }
    }

    /// The lines of the renewal, from the state and the code of its cause.
    public static func renewal(_ renewal: VpnRenewal) -> [String] {
        let cause = renewal.cause.map(causeWords)
        switch renewal.state {
        case "scheduled":
            return ["Renews on \(renewal.due?.shown ?? "?")."]
        case "due":
            return ["Renewal is due. pledge tries it, and again every hour."]
        case "retrying":
            return ["Renewal did not work (\(cause ?? "no reason given")). pledge tries again every hour."]
        case "refused":
            return [
                "The site does not renew this certificate (\(cause ?? "no reason given")).",
                "A new setup with a new bundle from an administrator is needed.",
            ]
        case "unusable":
            return [
                "The signer's answer is not a certificate pledge takes (\(cause ?? "no reason given")).",
                "Tell an administrator.",
            ]
        case "expired":
            return ["The certificate has ended. A new setup is needed."]
        case let other:
            return ["Renewal: \(Outside.escape(other))."]
        }
    }

    static func causeWords(_ code: String) -> String {
        switch code {
        case "not-tried": return "not tried yet"
        case "unreachable": return "the signer cannot be reached"
        case "timed-out": return "the signer did not answer in time"
        case "unexpected-status": return "the signer's answer is not one a renewal gets"
        case "tls": return "the secure connection to the signer failed"
        case "local": return "pledge cannot use what it keeps for the renewal"
        case "rejected": return "the signer rejected the request"
        case "revoked": return "the certificate is revoked"
        case "expired": return "the certificate has expired"
        case "unknown-certificate": return "the signer does not know the certificate"
        case "bad-certificate": return "the signer does not accept the certificate"
        case "other-site": return "it is for another site"
        case "other-person": return "it is for another person"
        case "not-newer": return "it is not newer than the certificate pledge holds"
        case "bad-vpn-certificate": return "it fails a check of the VPN certificate"
        case "ended": return "the certificate has ended"
        default: return Outside.escape(code)
        }
    }

    /// Why a call of the VPN was refused, by the command and the code. Nothing was changed by a refusal.
    public static func refusal(command: String, code: String) -> String? {
        switch (command, code) {
        case ("vpn.certificate", "no-vpn"), ("vpn.profile", "no-vpn"):
            return "pledge was not set up with a VPN, or holds no VPN key. Nothing was changed"
        case ("vpn.certificate", "bad-vpn-key"): return "the VPN key cannot be used. Nothing was changed"
        case ("vpn.certificate", "other-site"): return "the certificate is for another site. Nothing was changed"
        case ("vpn.certificate", "other-person"): return "the certificate is for another person. Nothing was changed"
        case ("vpn.certificate", "not-newer"):
            return "the certificate is not newer than the one pledge holds. Nothing was changed"
        case ("vpn.certificate", "bad-vpn-certificate"):
            return "the file is not a VPN certificate pledge takes. Nothing was changed"
        case ("vpn.certificate", "unavailable"): return "pledge could not write it down. Nothing was changed"
        case ("vpn.certificate", "bad-arguments"): return "pledge did not take the file the app sent. Nothing was changed"
        case ("vpn.profile", "no-profile"):
            return "pledge has written no profile: it holds no certificate yet, or this is no Mac"
        case ("vpn.profile", "unavailable"): return "pledge cannot read what it keeps of the profile"
        case ("vpn.retire", "not-found"): return "pledge holds no VPN key"
        case ("vpn.retire", "presence-denied"): return "declined, or nobody answered in time. Nothing was deleted"
        case ("vpn.retire", "unavailable"): return "pledge could not delete it, or could not ask you"
        default: return nil
        }
    }
}

/// A certificate file the person picked, read for `vpn.certificate`: a regular file of at most 16 KiB, sent as base64.
public enum VpnCertificateFile {
    public static let limit = 16 * 1024

    public enum Failure: Error, Equatable, Sendable {
        case unreadable
        case tooLarge

        public var words: String {
            switch self {
            case .unreadable: return "That file cannot be read."
            case .tooLarge: return "That file is too large to be a VPN certificate (16 KiB at most)."
            }
        }
    }

    /// Reads at most `limit` bytes of the file, never more than one byte over to tell that it is too large.
    public static func base64(path: String) -> Result<String, Failure> {
        var info = stat()
        guard lstat(path, &info) == 0, (info.st_mode & S_IFMT) == S_IFREG else { return .failure(.unreadable) }
        guard let handle = FileHandle(forReadingAtPath: path) else { return .failure(.unreadable) }
        defer { try? handle.close() }
        guard let data = try? handle.read(upToCount: limit + 1) else { return .failure(.unreadable) }
        if data.count > limit { return .failure(.tooLarge) }
        return .success(data.base64EncodedString())
    }
}
