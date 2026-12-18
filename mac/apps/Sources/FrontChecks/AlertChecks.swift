import Foundation
import PledgeModel
import PreserveModel
import SocketClient

/// What the apps tell a person who has not opened them (the record, point 4): the rule is a function of the states the
/// models hold, so it is checked here with no Mac, and what posts it is the Mac's to show (hand property `notify`).
func alertChecks() {
    // 2027-01-15T08:00:00Z.
    let now = Date(timeIntervalSince1970: 1_800_000_000)

    func json(_ text: String) throws -> JSONValue { try JSONValue.parse(Data(text.utf8)) }

    func preserve(_ pairs: String, link: PreserveState.Link = .connected) throws -> PreserveState {
        var state = PreserveState()
        state.link = link
        state.status = try PreserveStatus(
            json(
                #"{"can":[],"targets":[],"sources":[],"jobs":[],"questions":[],"health":{"level":"ok","exit_code":0,"pairs":["#
                    + pairs + "]}}"))
        return state
    }
    func pair(
        _ source: String = "home", freshness: String = "fresh", outcome: String? = "ok", success: Int64? = 1_799_900_000,
        reasons: String = ""
    ) -> String {
        let outcome = outcome.map { #""\#($0)""# } ?? "null"
        let success = success.map(String.init) ?? "null"
        return
            #"{"source":"\#(source)","target":"offsite","level":"ok","freshness":"\#(freshness)","last_outcome":\#(outcome),"last_success":\#(success),"unreadable":0,"reasons":[\#(reasons)]}"#
    }
    func kinds(_ state: PreserveState) -> [String] { PreserveAlerts.states(state, now: now)?.map(\.kind) ?? ["unknown"] }

    func vpn(profile: String, renewal: String, code: String? = nil) throws -> PledgeSnapshot {
        var snapshot = PledgeSnapshot()
        snapshot.link = .connected
        let site = code.map { #"{"code":"\#($0)","problem":"PROBLEM-SENTENCE"}"# }
            ?? #"{"site":"harbor","writes_profiles":true,"profile":\#(profile),"renewal":\#(renewal)}"#
        snapshot.status = try PledgeStatus(json(#"{"version":"1","vpn":"# + site + "}"))
        return snapshot
    }
    func renewal(_ state: String, ends: String = "2027-04-13T00:00:00Z") -> String {
        #"{"state":"\#(state)","cause":null,"due":"2027-02-12T08:00:00Z","not_after":"\#(ends)","why":"WHY-SENTENCE"}"#
    }
    let waiting =
        #"{"written":"2027-01-10T08:00:00Z","certificate_from":"2027-01-10T00:00:00Z","identities":["eva@admins.vpn.harbor.example"],"waits":true,"old_ends":"2027-03-01T00:00:00Z"}"#
    let installed = waiting.replacingOccurrences(of: #""waits":true,"old_ends":"2027-03-01T00:00:00Z""#, with: #""waits":false"#)

    Harness.check("a_notification_follows_only_the_listed_changes") {
        // preserve: the states of the table, and nothing for the states that are not in it.
        expectEqual(kinds(try preserve(pair())), [], "a backup in order")
        expectEqual(kinds(try preserve(pair(freshness: "pending", outcome: nil, success: nil))), [], "before the grace")
        expectEqual(kinds(try preserve(pair(freshness: "overdue"))), [], "overdue after a good run")
        for outcome in ["cancelled", "deferred", "incomplete", "not-run"] {
            expectEqual(kinds(try preserve(pair(freshness: "overdue", outcome: outcome))), [], "overdue after \(outcome)")
        }
        expectEqual(kinds(try preserve(pair(freshness: "overdue", outcome: "failed"))), ["preserve-failing"], "failing")
        expectEqual(kinds(try preserve(pair(freshness: "stale", outcome: "failed"))), ["preserve-stale"], "stale, not failing too")
        let stale = try preserve(pair(freshness: "stale", success: 1_799_136_000))
        let told = PreserveAlerts.states(stale, now: now)?.first
        expectEqual(told?.title, "No backup for 10 days")
        expectEqual(told?.body, "Your Mac's backup has not completed since 2027-01-05.")
        let never = PreserveAlerts.states(try preserve(pair(freshness: "stale", outcome: nil, success: nil)), now: now)?.first
        expectEqual(never?.title, "No backup yet", "a pair never seen past its grace")
        for (code, kind) in [
            ("no-file-access", "preserve-no-file-access"), ("excludes-refused", "preserve-excludes-refused"),
        ] {
            let state = try preserve(pair(reasons: #"{"cause":"\#(code)"}"#))
            expectEqual(kinds(state), [kind], code)
        }
        expectEqual(kinds(try preserve(pair(reasons: #""empty-snapshot""#))), ["preserve-empty-snapshot"])
        for reason in [#""snapshot-shrank""#, #"{"unreadable":"3"}"#, #"{"cause":"check-failed"}"#, #""limits-unknown""#] {
            expectEqual(kinds(try preserve(pair(reasons: reason))), [], "no notification for \(reason)")
        }
        var down = try preserve(pair(freshness: "stale"))
        down.link = .down(.notRunning)
        expect(PreserveAlerts.states(down, now: now) == nil, "a preserve that is not connected is not a state")

        // preserve: the first success is a change, seen between two states of one connection.
        let before = try preserve(pair(outcome: nil, success: nil))
        let after = try preserve(pair())
        expectEqual(PreserveAlerts.events(from: before, to: after).map(\.title), ["First backup done"])
        expectEqual(PreserveAlerts.events(from: after, to: after), [], "no change")
        expectEqual(PreserveAlerts.events(from: PreserveState(), to: after), [], "the state at the start is no change")
        expectEqual(PreserveAlerts.events(from: try preserve(""), to: after), [], "a pair that is new")

        // pledge: only the VPN, and only where it needs the person.
        func pledgeKinds(_ snapshot: PledgeSnapshot) -> [String] {
            PledgeAlerts.states(snapshot, now: now)?.map(\.kind) ?? ["unknown"]
        }
        expectEqual(pledgeKinds(try vpn(profile: installed, renewal: renewal("scheduled"))), [], "in order")
        expectEqual(pledgeKinds(try vpn(profile: installed, renewal: renewal("due"))), [], "due")
        expectEqual(pledgeKinds(try vpn(profile: installed, renewal: renewal("retrying"))), [], "retrying, far from the end")
        expectEqual(
            pledgeKinds(try vpn(profile: installed, renewal: renewal("retrying", ends: "2027-01-20T00:00:00Z"))),
            ["vpn-certificate"], "retrying, within 7 days of the end")
        let waits = PledgeAlerts.states(try vpn(profile: waiting, renewal: renewal("scheduled")), now: now)?.first
        expectEqual(waits?.title, "A renewed VPN profile waits")
        expectEqual(waits?.body, "Install it in System Settings before 2027-03-01.")
        let refused = PledgeAlerts.states(try vpn(profile: installed, renewal: renewal("refused")), now: now)?.first
        expectEqual(refused?.title, "VPN certificate")
        expectEqual(refused?.body, "It ends on 2027-04-13 and is not renewed. Ask an administrator.")
        for state in ["unusable"] {
            expectEqual(pledgeKinds(try vpn(profile: installed, renewal: renewal(state))), ["vpn-certificate"], state)
        }
        let expired = PledgeAlerts.states(try vpn(profile: installed, renewal: renewal("expired")), now: now)?.first
        expectEqual(expired?.body, "It has ended.")
        expectEqual(pledgeKinds(try vpn(profile: installed, renewal: renewal("refused"))).count, 1)
        expectEqual(pledgeKinds(try vpn(profile: waiting, renewal: renewal("refused"))), ["vpn-certificate", "vpn-profile-waits"])
        expectEqual(pledgeKinds(try vpn(profile: "null", renewal: "null", code: "unavailable")), ["unknown"], "unreadable")
        var connecting = try vpn(profile: waiting, renewal: renewal("scheduled"))
        connecting.link = .connecting
        expect(PledgeAlerts.states(connecting, now: now) == nil, "pledge is not connected")
        var none = PledgeSnapshot()
        none.link = .connected
        none.status = try PledgeStatus(json(#"{"version":"1","vpn":null}"#))
        expectEqual(PledgeAlerts.states(none, now: now)?.count, 0, "a pledge with no VPN")

        // How often: on the change into a state, once; again after a day while it lasts; withdrawn when it ends.
        var book = AlertBook()
        let one = AppAlert(kind: "a", title: "A", body: "a")
        let two = AppAlert(kind: "b", title: "B", body: "b")
        expectEqual(book.plan(states: [one], now: now).post, [one], "posted where the app starts with it")
        expectEqual(book.plan(states: [one], now: now.addingTimeInterval(3600)), AlertPlan(), "not again within the day")
        expectEqual(book.plan(states: [one, two], now: now.addingTimeInterval(7200)).post, [two], "a new state, the old one not again")
        expectEqual(book.plan(states: [one, two], now: now.addingTimeInterval(86_400 + 60)).post, [one], "again after a day, one at a time")
        expectEqual(book.plan(states: [one, two], now: now.addingTimeInterval(86_400 + 7_300)).post, [two], "the next one, a day after its own post")
        expectEqual(book.plan(states: [two], now: now.addingTimeInterval(86_400 + 7_400)).withdraw, ["a"], "withdrawn when it ends")
        expectEqual(book.plan(states: [one, two], now: now.addingTimeInterval(86_400 + 7_500)).post, [one], "posted again on the change back")
        var events = AlertBook()
        let first = AppAlert(kind: "e", title: "E", body: "e")
        expectEqual(events.plan(states: [], events: [first, first], now: now).post, [first])
        expectEqual(events.plan(states: [], now: now).post, [first], "an event that was queued is not lost")
        expectEqual(events.plan(states: [], now: now), AlertPlan(), "and is told once")
    }

    Harness.check("a_notification_holds_no_path_or_name") {
        // Every state at once, with names, paths and sentences that look like what must never be told.
        let marks = [
            "/Users", "secret", "eva", "harbor", "offsite", "payroll", "WHY-SENTENCE", "PROBLEM-SENTENCE", "TOLD-SENTENCE",
            "mobileconfig", "@",
        ]
        let reasons =
            #"{"cause":"no-file-access"},{"cause":"excludes-refused"},"empty-snapshot",{"last-run":"failed"},{"unreadable":"/Users/eva/secret"}"#
        let loud = try preserve(
            pair("/Users/eva/secret payroll", freshness: "stale", outcome: "failed", success: 1_799_136_000, reasons: reasons)
                + "," + pair("payroll", freshness: "overdue", outcome: "failed", reasons: reasons))
        var texts: [String] = []
        for alert in PreserveAlerts.states(loud, now: now) ?? [] { texts += [alert.kind, alert.title, alert.body, alert.identifier] }
        let before = try preserve(pair("/Users/eva/secret payroll", outcome: nil, success: nil))
        let after = try preserve(pair("/Users/eva/secret payroll"))
        for alert in PreserveAlerts.events(from: before, to: after) { texts += [alert.kind, alert.title, alert.body, alert.identifier] }
        expectEqual((PreserveAlerts.states(loud, now: now) ?? []).count, 5, "every state of preserve told")

        let all = try vpn(
            profile: waiting.replacingOccurrences(of: "harbor.example", with: "harbor.example/private/secret"),
            renewal: #"{"state":"refused","cause":"revoked","due":"2027-02-12T08:00:00Z","not_after":"2027-04-13T00:00:00Z","why":"WHY-SENTENCE","told":["TOLD-SENTENCE"]}"#)
        let told = PledgeAlerts.states(all, now: now) ?? []
        expectEqual(told.count, 2, "every state of pledge told")
        for alert in told { texts += [alert.kind, alert.title, alert.body, alert.identifier] }
        expect(!texts.isEmpty, "something was told")
        for text in texts {
            for mark in marks { expect(!text.lowercased().contains(mark.lowercased()), "\"\(text)\" holds \(mark)") }
            expect(text.range(of: #"[^A-Za-z0-9 .,'\-:]"#, options: .regularExpression) == nil, "\"\(text)\" holds a character no fixed word has")
        }
    }
}
