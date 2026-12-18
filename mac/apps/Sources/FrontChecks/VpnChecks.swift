import Foundation
import PledgeModel
import SocketClient

/// The row "VPN" of pledge's app, from the answers `keys.list` and `status` give for each state of the record's table.
/// pledge's own sentences (`why`, `problem`, `told`) and the path of the profile it wrote are in every answer here, with
/// marks that no row may show.
func vpnChecks() {
    Harness.check("the_vpn_row_is_worded_from_codes_only") {
        let marks = ["WHY-SENTENCE", "PROBLEM-SENTENCE", "TOLD-SENTENCE", "/private/secret", ".mobileconfig"]

        func json(_ text: String) throws -> JSONValue { try JSONValue.parse(Data(text.utf8)) }
        func key(_ members: String) throws -> VpnKey? {
            let value = try json("{" + members + #","problem":"PROBLEM-SENTENCE"}"#)
            return VpnKey(value)
        }
        func renewal(_ state: String, _ cause: String?) -> String {
            let cause = cause.map { #""\#($0)""# } ?? "null"
            return #""renewal":{"state":"\#(state)","cause":\#(cause),"why":"WHY-SENTENCE","due":"2027-02-12T08:00:00Z","not_after":"2027-04-13T00:00:00Z"}"#
        }
        func status(profile: String, _ renewal: String) throws -> VpnStatus? {
            let value = try json(
                #"{"site":"harbor","writes_profiles":true,"certificate_from":"2027-01-10T00:00:00Z","profile":"#
                    + profile + "," + renewal + #","told":["TOLD-SENTENCE"],"profile_file":"/private/secret/harbor.mobileconfig"}"#)
            return VpnStatus(value)
        }
        let written = #"{"written":"2027-01-10T08:00:00Z","certificate_from":"2027-01-10T00:00:00Z","identities":["eva@admins.vpn.harbor.example"],"waits":false}"#
        let waiting = written.replacingOccurrences(
            of: #""waits":false"#, with: #""waits":true,"old_ends":"2027-03-01T00:00:00Z""#)
        let usable = try key(#""usable":true,"certificate":true,"not_after":"2027-03-01T00:00:00Z""#)
        let scheduled = renewal("scheduled", nil)

        func row(_ key: VpnKey?, _ status: VpnStatus?, _ after: VpnAfter? = nil, what: String) throws -> VpnRow {
            guard let row = VpnRow.of(key: key, status: status, after: after) else {
                throw CheckFailed("\(what): no row")
            }
            let text = row.lines.joined(separator: "\n")
            for mark in marks { expect(!text.contains(mark), "\(what): the row shows \(mark): \(text)") }
            return row
        }

        // The key cannot be used: the way out is to retire it.
        let broken = try row(
            try key(#""usable":false,"code":"bad-vpn-key""#), try status(profile: "null", scheduled), what: "a key that cannot be used")
        expectEqual(broken.button, .retire)
        expect(broken.lines[0].contains("not one pledge can use"), broken.lines[0])
        // Waiting for the certificate.
        let waitingForCertificate = try row(
            try key(#""usable":true,"certificate":false"#), try status(profile: "null", scheduled), what: "no certificate yet")
        expectEqual(waitingForCertificate.button, .takeCertificate)
        // A certificate and no profile written.
        expectEqual(try row(usable, try status(profile: "null", scheduled), what: "no profile").button, .takeCertificate)
        // A profile, and one that waits.
        let profile = try row(usable, try status(profile: written, scheduled), what: "a profile")
        expectEqual(profile.button, .openProfile)
        expect(profile.lines.contains { $0.contains("eva@admins.vpn.harbor.example") }, "the identities")
        let renewed = try row(usable, try status(profile: waiting, scheduled), what: "a renewed profile")
        expectEqual(renewed.button, .openProfile)
        expect(renewed.lines.contains { $0.contains("waits") }, "says that it waits")
        expect(renewed.lines.contains { $0.contains("ends on 2027-03-01T00:00:00Z") }, "says until when: \(renewed.lines)")
        // A profile written before pledge kept that date waits with no date.
        let undated = try row(
            usable, try status(profile: waiting.replacingOccurrences(of: #","old_ends":"2027-03-01T00:00:00Z""#, with: ""), scheduled),
            what: "a renewed profile with no date")
        expect(undated.lines.contains { $0.hasSuffix("before the old certificate ends.") }, "\(undated.lines)")
        // What the system said to the app's own call.
        let untrusted = try row(
            usable, try status(profile: written, scheduled), .handedOver(opened: true, trusted: false), what: "an untrusted root")
        expect(untrusted.lines.contains { $0.contains("not trusted") }, "the root is not trusted yet")
        expectEqual(untrusted.button, .openProfile)
        let unlisted = try row(
            usable, try status(profile: written, scheduled), .handedOver(opened: false, trusted: true), what: "a profile not listed")
        expect(unlisted.lines.contains { $0.contains("did not list") }, "System Settings did not list it")
        // The renewal's states: a line each, no button of their own, and none at all where the certificate has ended.
        let states: [(String, String?, String, VpnButton?)] = [
            ("scheduled", nil, "Renews on", .openProfile),
            ("due", "not-tried", "Renewal is due", .openProfile),
            ("retrying", "unreachable", "cannot be reached", .openProfile),
            ("refused", "revoked", "revoked", .openProfile),
            ("unusable", "other-site", "another site", .openProfile),
            ("expired", "ended", "has ended", nil),
        ]
        for (state, cause, words, button) in states {
            let one = try row(usable, try status(profile: written, renewal(state, cause)), what: "the renewal \(state)")
            expect(one.lines.contains { $0.contains(words) }, "\(state) says \(words): \(one.lines)")
            expectEqual(one.button, button, state)
            expect(one.canRetire, "the menu retires the key in \(state)")
        }
        // A state or a code this app does not know is shown as it came, escaped.
        let odd = try row(usable, try status(profile: written, renewal("later\\u001b", "x\\u001b")), what: "an unknown state")
        expect(!odd.lines.joined().contains("\u{1b}"), "escaped")
        // No VPN in the bundle: no row. Retired: only what to do next.
        expect(VpnRow.of(key: nil, status: nil, after: nil) == nil, "no row without a VPN")
        let retired = try row(nil, nil, .retired(site: Outside("harbor")), what: "retired")
        expect(retired.lines.contains { $0.contains("administrator") } && retired.button == nil, "\(retired)")
        expect(!retired.canRetire, "nothing to retire")
    }
}
