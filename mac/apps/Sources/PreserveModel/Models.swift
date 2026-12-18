import SocketClient

// What preserve says, as values. Codes stay the words preserve sent (`Words` gives the app's own sentences for them);
// names and paths are `Escaped`: preserve has escaped them.

func escaped(_ value: JSONValue) -> Escaped? { value.string.map(Escaped.init) }

func required(_ value: JSONValue, _ what: String) throws -> Escaped {
    guard let text = escaped(value) else { throw PreserveError.badAnswer("no \(what)") }
    return text
}

func items<T>(_ value: JSONValue, _ what: String, _ each: (JSONValue) throws -> T) throws -> [T] {
    guard let all = value.array else { throw PreserveError.badAnswer("no \(what)") }
    return try all.map(each)
}

/// A declared pair: one source backed up to one target.
public struct PreservePair: Hashable, Sendable, Identifiable {
    public let source: Escaped
    public let target: Escaped

    public init(source: Escaped, target: Escaped) {
        self.source = source
        self.target = target
    }

    public var id: String { source.raw + " " + target.raw }
}

public struct PreserveTarget: Equatable, Sendable, Identifiable {
    public let name: Escaped
    /// Whether the daemon holds its repository open.
    public let open: Bool
    /// `nil` before the daemon has tried to open it.
    public let reachable: Bool?

    public var id: String { name.raw }

    init(_ value: JSONValue) throws {
        name = try required(value["name"], "target name")
        open = value["open"].bool ?? false
        reachable = value["reachable"].bool
    }
}

public struct PreserveSource: Equatable, Sendable, Identifiable {
    public let name: Escaped
    public let path: Escaped

    public var id: String { name.raw }

    init(_ value: JSONValue) throws {
        name = try required(value["name"], "source name")
        path = escaped(value["path"]) ?? Escaped("")
    }
}

/// Why a pair is above `ok`: a word, or a word with what it is about (`{"last-run":"failed"}`).
public struct PreserveReason: Equatable, Sendable {
    public let word: String
    public let detail: String?

    init(_ value: JSONValue) {
        if let word = value.string {
            self.word = word
            detail = nil
        } else if let member = value.object?.first {
            word = member.key
            detail = member.value.string ?? member.value.int.map(String.init)
        } else {
            word = "?"
            detail = nil
        }
    }
}

/// What the snapshot of a pair's last success holds, from the engine's summary: numbers, never a path.
public struct PreserveLastSnapshot: Equatable, Sendable {
    public let files: Int64
    public let bytes: Int64
    /// The files of the success before, where preserve has them.
    public let previousFiles: Int64?

    public init(files: Int64, bytes: Int64, previousFiles: Int64?) {
        self.files = files
        self.bytes = bytes
        self.previousFiles = previousFiles
    }

    init?(_ value: JSONValue) {
        guard let files = value["files"].int, let bytes = value["bytes"].int else { return nil }
        self.init(files: files, bytes: bytes, previousFiles: value["previous_files"].int)
    }
}

public struct PreservePairHealth: Equatable, Sendable, Identifiable {
    public let pair: PreservePair
    public let level: String
    public let freshness: String
    public let lastOutcome: String?
    /// Seconds of the Unix epoch.
    public let lastSuccess: Int64?
    public let unreadable: Int64
    /// `nil` where preserve has no count of that snapshot (a success from before the counts were kept).
    public let lastSnapshot: PreserveLastSnapshot?
    public let reasons: [PreserveReason]

    public var id: String { pair.id }

    init(_ value: JSONValue) throws {
        pair = PreservePair(
            source: try required(value["source"], "pair source"), target: try required(value["target"], "pair target"))
        level = value["level"].string ?? "?"
        freshness = value["freshness"].string ?? "?"
        lastOutcome = value["last_outcome"].string
        lastSuccess = value["last_success"].int
        unreadable = value["unreadable"].int ?? 0
        lastSnapshot = PreserveLastSnapshot(value["last_snapshot"])
        reasons = (value["reasons"].array ?? []).map(PreserveReason.init)
    }
}

/// How the last prune, check or restore test of a target ended.
public struct PreserveTaskHealth: Equatable, Sendable {
    public let at: Int64
    public let result: String
    public let lastSuccess: Int64?
    public let cause: String?

    init?(_ value: JSONValue) {
        guard let at = value["at"].int else { return nil }
        self.at = at
        result = value["result"].string ?? "?"
        lastSuccess = value["last_success"].int
        cause = value["cause"].string
    }
}

public struct PreserveTargetHealth: Equatable, Sendable, Identifiable {
    public let target: Escaped
    public let level: String
    public let reasons: [String]
    public let prune: PreserveTaskHealth?
    public let check: PreserveTaskHealth?
    public let verify: PreserveTaskHealth?

    public var id: String { target.raw }

    init(_ value: JSONValue) throws {
        target = try required(value["target"], "target of a health")
        level = value["level"].string ?? "?"
        reasons = (value["reasons"].array ?? []).compactMap { $0.string }
        prune = PreserveTaskHealth(value["prune"])
        check = PreserveTaskHealth(value["check"])
        verify = PreserveTaskHealth(value["verify"])
    }
}

public struct PreserveJob: Equatable, Sendable, Identifiable {
    public let id: String
    public let kind: String
    public let target: Escaped
    public let source: Escaped?
    public let state: String
    public let started: Int64?
    public let finished: Int64?
    public let outcome: String?
    public let cause: String?
    public let bytes: Int64
    public let files: Int64
    public let unreadable: Int64
    public let snapshot: Escaped?
    public let repository: String?
    public let forgotten: Int64?
    public let kept: Int64?
    public let errors: Int64?
    public let warnings: Int64?
    public let result: String?
    public let cancelLate: Bool

    public var isFinished: Bool { state == "finished" }

    init(_ value: JSONValue) throws {
        guard let id = value["job"].string else { throw PreserveError.badAnswer("a job without a name") }
        self.id = id
        kind = value["kind"].string ?? "?"
        target = try required(value["target"], "target of a job")
        source = escaped(value["source"])
        state = value["state"].string ?? "?"
        started = value["started"].int
        finished = value["finished"].int
        outcome = value["outcome"].string
        cause = value["cause"].string
        bytes = value["bytes"].int ?? 0
        files = value["files"].int ?? 0
        unreadable = value["unreadable"].int ?? 0
        snapshot = escaped(value["snapshot"])
        repository = value["repository"].string
        forgotten = value["forgotten"].int
        kept = value["kept"].int
        errors = value["errors"].int
        warnings = value["warnings"].int
        result = value["result"].string
        cancelLate = value["cancel_late"].bool ?? false
    }
}

public struct PreserveSchedule: Equatable, Sendable {
    public struct Entry: Equatable, Sendable {
        public let pair: PreservePair
        public let state: String
        /// Where `later`.
        public let next: Int64?
        /// Where `deferred`.
        public let holds: [String]
    }

    public let every: Int64
    public let maxAge: Int64
    public let pairs: [Entry]

    public func entry(_ pair: PreservePair) -> Entry? { pairs.first { $0.pair == pair } }

    init(_ value: JSONValue) throws {
        every = value["every"].int ?? 0
        maxAge = value["max_age"].int ?? 0
        pairs = try items(value["pairs"], "pairs of the schedule") { one in
            Entry(
                pair: PreservePair(
                    source: try required(one["source"], "source"), target: try required(one["target"], "target")),
                state: one["state"].string ?? "?", next: one["next"].int,
                holds: (one["holds"].array ?? []).compactMap { $0.string })
        }
    }
}

/// The question preserve has the system ask the person. The app can only decline it.
public struct PreserveQuestion: Equatable, Sendable, Identifiable {
    public let id: String
    public let asks: String
    public let targets: [Escaped]
    /// Seconds of the Unix epoch.
    public let deadline: Int64
    public let closed: String?

    init(_ value: JSONValue) throws {
        guard let id = value["question"].string else { throw PreserveError.badAnswer("a question without a name") }
        self.id = id
        asks = value["asks"].string ?? "?"
        targets = (value["targets"].array ?? []).compactMap(escaped)
        deadline = value["deadline"].int ?? 0
        closed = value["closed"].string
    }
}

/// What a Mac backs up and may change of it, as `status.settings` and the topic `settings` give it: the sources and the
/// person's own list of what is left out. Each part says where it comes from and its `revision`, which a change names.
public struct PreserveSettings: Equatable, Sendable {
    public struct Sources: Equatable, Sendable {
        /// `default`, `file` (p-reserve.toml declares them: they are not changed from here) or `person`.
        public let from: String
        public let revision: String
        public let list: [PreserveSource]
    }

    public struct Excludes: Equatable, Sendable {
        /// Why the person's file cannot be used: a word, and the number of the line where a line is refused.
        public struct Refusal: Equatable, Sendable {
            public let reason: String
            public let line: Int64?
        }

        /// `default` (the built-in list, which `lines` then is) or `person` (the file).
        public let from: String
        public let revision: String
        /// As the file holds them, comments and empty lines included. They are the person's own text.
        public let lines: [String]
        public let refused: Refusal?
    }

    /// When the Mac backs up, as the person set it, the file declares it or the default has it. Seconds.
    public struct Schedule: Equatable, Sendable {
        /// `default`, `file` (p-reserve.toml declares it: not changed from here) or `person`.
        public let from: String
        public let revision: String
        public let every: Int64
        public let maxAge: Int64
        /// 0: no quiet moment is waited for.
        public let idleFor: Int64
        public let externalPower: Bool
        /// The network and the repository's answer hold a run, as the site's Mac has it; not the person's to change.
        public let network: Bool
        public let reachable: Bool
        /// The site's limit is now lower than what the person set: preserve goes by the limit, the values stay.
        public let clamped: Bool
    }

    /// How many snapshots are kept.
    public struct Retention: Equatable, Sendable {
        /// `site` (the bundle sets it and it binds), `file`, `person` or `default`.
        public let from: String
        public let revision: String
        /// `nil` where the site binds rules this preserve could not read.
        public let rules: RetentionRules?
    }

    /// What a change may be, so that the app offers only what preserve takes.
    public struct Bounds: Equatable, Sendable {
        public let everyMin: Int64
        public let everyMax: Int64
        public let maxAgeMax: Int64
        public let idleForMax: Int64
        public let keepMax: Int64
        public let sourcesMax: Int64
    }

    public let sources: Sources
    public let excludes: Excludes
    public let schedule: Schedule?
    public let retention: Retention?
    public let bounds: Bounds
    /// The most sources there may be.
    public var sourcesMax: Int64 { bounds.sourcesMax }

    public init(_ value: JSONValue) throws {
        let sources = value["sources"]
        let excludes = value["excludes"]
        guard let from = sources["from"].string, let revision = sources["revision"].string,
            let excludesFrom = excludes["from"].string, let excludesRevision = excludes["revision"].string
        else { throw PreserveError.badAnswer("settings without their parts") }
        self.sources = Sources(from: from, revision: revision, list: try items(sources["list"], "sources", PreserveSource.init))
        let refused = excludes["refused"]
        self.excludes = Excludes(
            from: excludesFrom, revision: excludesRevision, lines: (excludes["lines"].array ?? []).compactMap { $0.string },
            refused: refused["reason"].string.map { Excludes.Refusal(reason: $0, line: refused["line"].int) })
        let bounds = value["bounds"]
        self.bounds = Bounds(
            everyMin: bounds["every_min"].int ?? 0, everyMax: bounds["every_max"].int ?? 0,
            maxAgeMax: bounds["max_age_max"].int ?? 0, idleForMax: bounds["idle_for_max"].int ?? 0,
            keepMax: bounds["keep_max"].int ?? 0, sourcesMax: bounds["sources_max"].int ?? 0)
        let schedule = value["schedule"]
        if let from = schedule["from"].string, let revision = schedule["revision"].string,
            let every = schedule["every"].int, let maxAge = schedule["max_age"].int
        {
            self.schedule = Schedule(
                from: from, revision: revision, every: every, maxAge: maxAge, idleFor: schedule["idle_for"].int ?? 0,
                externalPower: schedule["external_power"].bool ?? false, network: schedule["network"].bool ?? false,
                reachable: schedule["reachable"].bool ?? false, clamped: schedule["clamped"].bool ?? false)
        } else {
            self.schedule = nil
        }
        let retention = value["retention"]
        if let from = retention["from"].string, let revision = retention["revision"].string {
            self.retention = Retention(from: from, revision: revision, rules: RetentionRules(retention["rules"]))
        } else {
            self.retention = nil
        }
    }

    /// The folders of the list that lie inside another folder of it, as `(inner, outer)`: their files are in both.
    /// Paths are compared as preserve wrote them, which are the real paths.
    public func nested() -> [(inner: PreserveSource, outer: PreserveSource)] {
        var found: [(inner: PreserveSource, outer: PreserveSource)] = []
        for inner in sources.list {
            for outer in sources.list where outer.name != inner.name {
                let kept = outer.path.raw.hasSuffix("/") ? outer.path.raw : outer.path.raw + "/"
                if inner.path.raw.hasPrefix(kept) { found.append((inner: inner, outer: outer)) }
            }
        }
        return found
    }
}

/// The whole present state, as `status` gives it and the events keep it.
public struct PreserveStatus: Equatable, Sendable {
    public var can: [String]
    public var targets: [PreserveTarget]
    public var sources: [PreserveSource]
    /// preserve's own judgment of the whole.
    public var level: String
    /// 0 ok, 1 warning, 2 critical, 3 unknown.
    public var exitCode: Int64
    public var pairs: [PreservePairHealth]
    public var targetHealth: [PreserveTargetHealth]
    public var jobs: [PreserveJob]
    public var schedule: PreserveSchedule?
    public var questions: [PreserveQuestion]
    /// `granted`, `missing` or `unknown`; `nil` where the platform has no such grant.
    public var fileAccess: String?
    /// What is backed up and may be changed; `nil` where this preserve is not a Mac's.
    public var settings: PreserveSettings?

    /// Whether this daemon does `word`: a front end hides what is not listed.
    public func can(_ word: String) -> Bool { can.contains(word) }

    public func job(_ id: String) -> PreserveJob? { jobs.first { $0.id == id } }

    public init(_ value: JSONValue) throws {
        can = (value["can"].array ?? []).compactMap { $0.string }
        targets = try items(value["targets"], "targets", PreserveTarget.init)
        sources = try items(value["sources"], "sources", PreserveSource.init)
        let health = value["health"]
        level = health["level"].string ?? "?"
        exitCode = health["exit_code"].int ?? 3
        pairs = try items(health["pairs"], "pairs", PreservePairHealth.init)
        targetHealth = try (health["targets"].array ?? []).map(PreserveTargetHealth.init)
        jobs = try items(value["jobs"], "jobs", PreserveJob.init)
        schedule = value["schedule"].isNull ? nil : try PreserveSchedule(value["schedule"])
        questions = try (value["questions"].array ?? []).map(PreserveQuestion.init)
        fileAccess = value["file_access"].string
        settings = value["settings"].isNull ? nil : try PreserveSettings(value["settings"])
    }
}

/// A record of `snapshots`.
public struct PreserveSnapshotRecord: Equatable, Sendable, Identifiable {
    public let id: String
    public let time: Int64?
    public let host: Escaped
    public let paths: [Escaped]
    public let tags: [Escaped]
    /// Only where preserve knows it: its absence does not mean none.
    public let unreadable: Int64?
    /// What the snapshot holds, only where it has a summary: its absence does not mean none.
    public let files: Int64?
    public let bytes: Int64?
    /// Some name of this record was cut: it cannot be handed back.
    public let clipped: Bool

    init(_ value: JSONValue) throws {
        guard let id = value["id"].string else { throw PreserveError.badAnswer("a snapshot without an id") }
        self.id = id
        time = value["time"].int
        host = escaped(value["host"]) ?? Escaped("")
        paths = (value["paths"].array ?? []).compactMap(escaped)
        tags = (value["tags"].array ?? []).compactMap(escaped)
        unreadable = value["unreadable"].int
        files = value["files"].int
        bytes = value["bytes"].int
        clipped = value["clipped"].bool ?? false
    }

    /// Where a look into the snapshot starts: the directory that was backed up, or the root.
    public var start: String {
        paths.count == 1 && !clipped && paths[0].raw.hasPrefix("/") ? paths[0].raw : "/"
    }
}

/// An entry of a directory of a snapshot.
public struct PreserveEntry: Equatable, Sendable, Identifiable {
    public let name: Escaped
    public let kind: String
    public let size: Int64
    public let mtime: Int64?
    /// The name was cut: the entry cannot be named in a request.
    public let clipped: Bool
    /// Its path, as a request takes it: the directory's, `/` and the name as given.
    public let path: Escaped

    public var id: String { path.raw }
    public var isDirectory: Bool { kind == "dir" }

    init(_ value: JSONValue, in directory: String) throws {
        name = try required(value["name"], "entry name")
        kind = value["kind"].string ?? "?"
        size = value["size"].int ?? 0
        mtime = value["mtime"].int
        clipped = value["clipped"].bool ?? false
        path = Escaped((directory.hasSuffix("/") ? directory : directory + "/") + name.raw)
    }
}

/// A page of a directory; `next` asks for the following one.
public struct PreserveListing: Equatable, Sendable {
    /// The full id of the snapshot that was read.
    public let snapshot: String
    public let entries: [PreserveEntry]
    public let next: String?
}

/// The start of a file of a snapshot.
public struct PreservePreview: Equatable, Sendable {
    /// The most bytes one `read` gives.
    static let most: Int64 = 64 * 1024

    /// The size of the whole file.
    public let size: Int64
    /// The text, escaped line by line; `nil` where the bytes are no UTF-8 text.
    public let text: String?
    /// There is more of the file than was read.
    public let cut: Bool

    /// `bytes` are a file's own and not escaped by the daemon: each line is shown in the form of `Outside`, and the
    /// line breaks stay line breaks.
    init(bytes: [UInt8], size: Int64) {
        self.size = size
        cut = size > Int64(bytes.count)
        var whole = bytes[...]
        var decoded = String(bytes: whole, encoding: .utf8)
        // A part may end in the middle of a character.
        var dropped = 0
        while cut && decoded == nil && dropped < 3 && !whole.isEmpty {
            whole = whole.dropLast()
            dropped += 1
            decoded = String(bytes: whole, encoding: .utf8)
        }
        text = decoded.map { text in
            text.unicodeScalars.split(separator: "\n", omittingEmptySubsequences: false)
                .map { Outside.escape(String($0)) }
                .joined(separator: "\n")
        }
    }
}
