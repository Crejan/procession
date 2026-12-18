import Foundation
import SocketClient

/// What one rule of a retention keeps: the newest N snapshots of its kind, or every one.
public enum Keep: Equatable, Sendable {
    case count(Int64)
    case unlimited
}

/// The rules of a retention, as `settings.retention.rules` gives them and `retention.set` takes them: a rule that is
/// not there keeps nothing of its own.
public struct RetentionRules: Equatable, Sendable {
    public enum Kind: String, CaseIterable, Sendable {
        case last = "keep_last"
        case hourly = "keep_hourly"
        case daily = "keep_daily"
        case weekly = "keep_weekly"
        case monthly = "keep_monthly"
        case yearly = "keep_yearly"
        case withinDays = "keep_within_days"
    }

    public var keeps: [Kind: Keep]

    public init(_ keeps: [Kind: Keep] = [:]) { self.keeps = keeps }

    /// `nil` where `value` is not an object of rules.
    init?(_ value: JSONValue) {
        guard let members = value.object else { return nil }
        var keeps: [Kind: Keep] = [:]
        for kind in Kind.allCases {
            guard let member = members[kind.rawValue] else { continue }
            if let count = member.int {
                keeps[kind] = .count(count)
            } else if member.string == "unlimited" {
                keeps[kind] = .unlimited
            }
        }
        self.keeps = keeps
    }

    /// As `retention.set` and `retention.preview` take them.
    public var json: JSONValue {
        var members: [String: JSONValue] = [:]
        for (kind, keep) in keeps {
            switch keep {
            case .count(let count): members[kind.rawValue] = .int(count)
            case .unlimited: members[kind.rawValue] = .string("unlimited")
            }
        }
        return .object(members)
    }

    /// The rules that are set, in the order the words give them.
    public var set: [(kind: Kind, keep: Keep)] {
        Kind.allCases.compactMap { kind in keeps[kind].map { (kind: kind, keep: $0) } }
    }
}

/// What the person typed for each rule: nothing (the rule is not set), `all`, or a number. The app does not judge the
/// number's size: preserve's refusal is the check. A field that is neither makes no rules.
public struct RetentionDraft: Equatable, Sendable {
    public static let all = "all"

    public var text: [RetentionRules.Kind: String]

    public init(_ rules: RetentionRules?) {
        var text: [RetentionRules.Kind: String] = [:]
        for (kind, keep) in rules?.keeps ?? [:] {
            switch keep {
            case .count(let count): text[kind] = String(count)
            case .unlimited: text[kind] = Self.all
            }
        }
        self.text = text
    }

    /// `nil` where a field is neither empty, `all` nor a whole number.
    public func rules() -> RetentionRules? {
        var keeps: [RetentionRules.Kind: Keep] = [:]
        for (kind, raw) in text {
            let field = raw.trimmingCharacters(in: .whitespaces)
            if field.isEmpty { continue }
            if field.lowercased() == Self.all {
                keeps[kind] = .unlimited
            } else if let count = Int64(field), field.allSatisfy({ $0.isASCII && $0.isNumber }) {
                keeps[kind] = .count(count)
            } else {
                return nil
            }
        }
        return RetentionRules(keeps)
    }
}

/// How many snapshots a prune by some rules would forget and keep: what `retention.preview` answers.
public struct RetentionPreview: Equatable, Sendable {
    public let forget: Int64
    public let keep: Int64

    init(_ value: JSONValue) throws {
        guard let forget = value["forget"].int, let keep = value["keep"].int else {
            throw PreserveError.badAnswer("retention.preview without counts")
        }
        self.forget = forget
        self.keep = keep
    }

    /// Whether `self`, the counts of new rules, keeps fewer snapshots than `now`, the counts of the present ones.
    public func keepsLess(than now: RetentionPreview) -> Bool { keep < now.keep }
}

/// The values a person may pick for the schedule, so that the app offers only what preserve takes: the usual steps
/// within the bounds, and the value now set even where it is not a usual step.
public enum ScheduleChoices {
    private static let minute: Int64 = 60
    private static let hour: Int64 = 3600

    public static func every(_ bounds: PreserveSettings.Bounds, now: Int64) -> [Int64] {
        let steps = [15, 30, 45, 60, 90, 120, 180, 240, 360, 480, 720, 1440].map { $0 * minute }
        return within(steps, low: bounds.everyMin, high: min(bounds.everyMax, bounds.maxAgeMax), now: now)
    }

    /// The longest wait for a quiet moment, never below what `every` is to be.
    public static func maxAge(_ bounds: PreserveSettings.Bounds, every: Int64, now: Int64) -> [Int64] {
        let steps = [30, 45, 60, 90, 120, 180, 240, 360, 480, 720, 1440, 1560].map { $0 * minute }
        return within(steps, low: every, high: bounds.maxAgeMax, now: now)
    }

    public static func idleFor(_ bounds: PreserveSettings.Bounds, now: Int64) -> [Int64] {
        let steps = [0, 1, 3, 5, 10, 15, 30].map { $0 * minute }
        return within(steps, low: 0, high: bounds.idleForMax, now: now)
    }

    private static func within(_ steps: [Int64], low: Int64, high: Int64, now: Int64) -> [Int64] {
        var all = steps.filter { $0 >= low && $0 <= high }
        if now >= low && now <= high && !all.contains(now) { all.append(now) }
        return all.sorted()
    }
}
