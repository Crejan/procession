import Foundation
import SocketClient

/// One entry of the record, as pledge holds it.
public struct RecordEntry: Identifiable, Equatable, Sendable {
    public let seq: Int64
    public let value: JSONValue

    public var id: Int64 { seq }

    public init?(_ value: JSONValue) {
        guard let seq = value["seq"].int else { return nil }
        self.seq = seq
        self.value = value
    }

    public var time: Outside { Outside(value["time"].string ?? "") }
    public var type: String { value["type"].string ?? "" }
    /// The event's name for an entry of type `event`.
    public var event: String? { type == "event" ? value["event"].string : nil }

    /// What the entry says, in the words and the order of `pledge history`, safe to show.
    public var words: String {
        if value["too_large"].bool == true {
            return "an entry of \(value["bytes"].int ?? 0) bytes, too large to send: `pledge history` shows it"
        }
        var line = Outside.escape(type)
        func add(_ label: String, _ text: String?) {
            if let text { line += " \(label)\(Outside.escape(text))" }
        }
        func text(_ name: String) -> String? { value[name].string }
        func peer() -> String? { value["peer"]["uid"].int.map(String.init) }
        switch type {
        case "signing-request":
            add("", text("result"))
            add("(", text("reason").map { $0 + ")" })
            add("program=", text("program") ?? text("program_hash"))
            add("", text("use"))
            add("user=", text("user"))
            add("host=", text("host") ?? text("host_fingerprint"))
            add("namespace=", text("namespace"))
            add("key=", text("key_fingerprint"))
        case "received":
            add("person=", text("person"))
            add("agent=", text("delegation"))
            add("call=", text("call"))
            add("action=", text("action"))
            add("peer-uid=", peer())
        case "request":
            add("", text("result"))
            add("(", text("reason").map { $0 + ")" })
            add("why=", text("why"))
            add("mode=", text("mode"))
            add("peer-uid=", peer())
            add("person=", text("person"))
            add("agent=", text("delegation"))
            add("call=", text("call"))
            add("action=", text("action"))
            add("narrowed=", text("narrowed"))
            add("key=", text("key"))
            add("last-entry-before-start=", text("last_entry_before_start"))
        case "event":
            add("", text("event"))
            for name in [
                "site", "person", "program", "purpose", "key_fingerprint", "count", "delegation", "by", "broker",
                "host", "name", "url", "code", "tag", "why",
            ] {
                add("\(name)=", text(name))
            }
        default:
            break
        }
        return line
    }
}

/// A place where the record's chain does not hold.
public struct RecordBreak: Equatable, Sendable {
    public let line: Int64
    public let problem: Outside
}

/// One reply of the command `record`.
public struct RecordPage: Equatable, Sendable {
    public let entries: [RecordEntry]
    /// What to give as `after` for the next page; `nil` at the end.
    public let next: Int64?
    public let startsAt: Int64?
    public let breaks: [RecordBreak]
    public let breaksTotal: Int64
    public let clockBack: Int64

    public init(_ data: JSONValue) throws {
        guard let list = data["entries"].array else { throw PledgeError.badAnswer("record without entries") }
        entries = try list.map { value in
            guard let entry = RecordEntry(value) else { throw PledgeError.badAnswer("an entry without seq") }
            return entry
        }
        next = data["next"].int
        startsAt = data["starts_at"].int
        breaks = (data["breaks"].array ?? []).map { one in
            RecordBreak(line: one["line"].int ?? 0, problem: Outside(one["problem"].string ?? ""))
        }
        breaksTotal = data["breaks_total"].int ?? Int64(breaks.count)
        clockBack = data["clock_back"].int ?? 0
    }
}

/// The part of the record the app holds: a run of entries with no hole in it, oldest first.
public struct RecordBook: Equatable, Sendable {
    /// The most entries kept while new ones come in.
    public static let most = 10_000

    public private(set) var entries: [RecordEntry] = []
    /// Where what pledge keeps starts, if earlier entries were removed.
    public private(set) var startsAt: Int64?
    public private(set) var breaks: [RecordBreak] = []
    public private(set) var breaksTotal: Int64 = 0
    public private(set) var clockBack: Int64 = 0

    public init() {}

    public var first: Int64? { entries.first?.seq }
    public var last: Int64? { entries.last?.seq }

    /// Whether pledge keeps entries before the first one here.
    public var hasOlder: Bool {
        guard let first else { return false }
        return first > max(startsAt ?? 1, 1)
    }

    /// The `after` that gives the `window` entries up to `last`.
    public static func after(last: Int64, window: Int) -> Int64 { max(0, last - Int64(window)) }

    /// A page of the command `record`: its entries, each once, and what it says of the whole file.
    public mutating func take(_ page: RecordPage) {
        var known = Set(entries.map { $0.seq })
        let new = page.entries.filter { known.insert($0.seq).inserted }
        if !new.isEmpty { entries = (entries + new).sorted { $0.seq < $1.seq } }
        startsAt = page.startsAt
        breaks = page.breaks
        breaksTotal = page.breaksTotal
        clockBack = page.clockBack
    }

    /// An entry that came as an event. `false` where entries before it are missing: it is not taken then, and the
    /// caller reads `record` after `last`.
    public mutating func take(_ entry: RecordEntry) -> Bool {
        if let last {
            if entry.seq <= last { return true }
            if entry.seq > last + 1 { return false }
        }
        entries.append(entry)
        if entries.count > Self.most { entries.removeFirst(entries.count - Self.most) }
        return true
    }
}
