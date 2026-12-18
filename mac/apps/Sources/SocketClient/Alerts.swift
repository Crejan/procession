import Foundation

// What an app tells a person who has not opened it (the record `what-the-mac-apps-gain-for-the-next-candidate`,
// point 4). The rule is here and in the two models, as values, so that a check without a Mac can hold it: which
// states notify, in which words, and how often. What posts is the app (`AppFrame`).

/// One notification: the words are fixed per kind, with numbers and dates only. `kind` names the state, never what the
/// state is about (no path, name, site, person or host is in a kind or in a word).
public struct AppAlert: Equatable, Sendable {
    public let kind: String
    public let title: String
    public let body: String

    public init(kind: String, title: String, body: String) {
        self.kind = kind
        self.title = title
        self.body = body
    }

    /// What the system is given as the notification's identifier: the kind, so that a post replaces its earlier one.
    public var identifier: String { AppAlert.identifier(kind: kind) }

    public static func identifier(kind: String) -> String { "de.c-it-work.procession.alert." + kind }
}

/// What the app does with the notification center now.
public struct AlertPlan: Equatable, Sendable {
    public var post: [AppAlert] = []
    public var withdraw: [String] = []

    public init(post: [AppAlert] = [], withdraw: [String] = []) {
        self.post = post
        self.withdraw = withdraw
    }
}

/// When a state was told: a state is posted on the change into it, again at most once a day while it lasts, and once
/// where the app starts with it there. It is withdrawn when it ends. A call posts at most one notification; the rest
/// follow with the next call, which the app makes at each change of state and each minute.
public struct AlertBook: Equatable, Sendable {
    public static let again: TimeInterval = 24 * 3600

    private var posted: [String: Date] = [:]
    private var queued: [AppAlert] = []

    public init() {}

    /// `states` are the notifications of the states that are there now, in the order of their weight. `events` are
    /// changes that are no state (a first backup): each is posted once and never withdrawn.
    public mutating func plan(states: [AppAlert], events: [AppAlert] = [], now: Date) -> AlertPlan {
        var plan = AlertPlan()
        let here = Set(states.map(\.kind))
        for kind in posted.keys.sorted() where !here.contains(kind) {
            posted[kind] = nil
            plan.withdraw.append(kind)
        }
        queued.append(contentsOf: events)
        if !queued.isEmpty {
            plan.post = [queued.removeFirst()]
            return plan
        }
        for state in states {
            if let before = posted[state.kind], now.timeIntervalSince(before) < AlertBook.again { continue }
            posted[state.kind] = now
            plan.post = [state]
            break
        }
        return plan
    }
}

/// Dates in a notification: a day, never a time, and only from a value of the daemon's that has the form of one.
public enum AlertDate {
    /// `2027-03-01` from `2027-03-01T00:00:00Z`; nil where the text is not a timestamp of that form.
    public static func day(rfc3339 text: String) -> String? {
        let scalars = Array(text.unicodeScalars)
        guard scalars.count >= 11, scalars[10] == "T" else { return nil }
        for (index, scalar) in scalars.prefix(10).enumerated() {
            if index == 4 || index == 7 {
                guard scalar == "-" else { return nil }
            } else {
                guard ("0"..."9").contains(scalar) else { return nil }
            }
        }
        return String(String.UnicodeScalarView(scalars.prefix(10)))
    }

    /// The UTC day of seconds of the Unix epoch.
    public static func day(epoch seconds: Int64) -> String {
        // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
        let days = Int64((Double(seconds) / 86400).rounded(.down))
        let z = days + 719_468
        let era = (z >= 0 ? z : z - 146_096) / 146_097
        let doe = z - era * 146_097
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100)
        let mp = (5 * doy + 2) / 153
        let day = doy - (153 * mp + 2) / 5 + 1
        let month = mp < 10 ? mp + 3 : mp - 9
        let year = yoe + era * 400 + (month <= 2 ? 1 : 0)
        func two(_ value: Int64) -> String { value < 10 ? "0\(value)" : "\(value)" }
        return "\(year)-\(two(month))-\(two(day))"
    }

    /// The seconds of the Unix epoch of a timestamp of the form the daemons write (`2027-03-01T00:00:00Z`).
    public static func epoch(rfc3339 text: String) -> Int64? {
        guard day(rfc3339: text) != nil else { return nil }
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime]
        if let date = formatter.date(from: text) { return Int64(date.timeIntervalSince1970) }
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return formatter.date(from: text).map { Int64($0.timeIntervalSince1970) }
    }
}
