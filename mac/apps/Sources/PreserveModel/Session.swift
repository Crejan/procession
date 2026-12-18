import Foundation
import SocketClient

/// The app's own run of several jobs. A repository takes one writing job at a time, so each is asked for when the one
/// before it has ended.
public struct PreserveRun: Equatable, Sendable {
    public enum Step: Equatable, Sendable {
        case reprovision(Escaped)
        case backup(PreservePair)
    }

    /// Not accepted by preserve yet.
    public var waiting: [Step] = []
    /// The jobs of this run that preserve accepted.
    public var jobs: [String] = []
    /// The job whose end the next step waits for: one of this run, or the one that holds the repository.
    public var current: String?
    /// A step is asked for and not answered yet.
    public var asking = false

    public var isGoing: Bool { asking || current != nil || !waiting.isEmpty }
}

/// Everything a view shows. Where preserve is not connected there is no status: nothing old is shown as the present.
public struct PreserveState: Equatable, Sendable {
    public enum Link: Equatable, Sendable {
        case connecting
        case connected
        case down(PreserveError)
    }

    public var link: Link = .connecting
    public var status: PreserveStatus?
    public var lastFailure: String?
    /// Where each restore job this app started writes: preserve's job names no path.
    public var destinations: [String: String] = [:]
    public var run = PreserveRun()

    public init() {}

    public func can(_ word: String) -> Bool { status?.can(word) ?? false }
}

/// Keeps the state of one preserve current: it subscribes, reads `status`, takes each event's object in place of the
/// one it holds, and starts over when the connection ends. Reading a repository has a connection of its own, which
/// stays open, so that the person's yes holds for what follows.
public final class PreserveSession: @unchecked Sendable {
    /// How long a request that reads a repository may take: macOS may be asking the person.
    private static let reading: TimeInterval = 900
    private static let quick: TimeInterval = 30
    /// A pair ages with no event: `status` is asked again now and then.
    private static let again: TimeInterval = 60

    private let socketPath: String
    private let retry: TimeInterval
    /// How long `status` may stay unanswered: a preserve that accepts and says nothing is a link that is down, with
    /// its cause shown, and never a window that waits.
    private let answerWithin: TimeInterval
    private let publish: @Sendable (PreserveState) -> Void

    private let lock = NSRecursiveLock()
    private let opening = NSLock()
    private var state = PreserveState()
    private var main: PreserveConnection?
    private var browse: PreserveConnection?
    /// Counts the connections, so that what an earlier one says is not applied to a later one.
    private var generation = 0
    private var statusSeq: Int64 = 0
    private var statusAsked = false
    /// When the `status` that is not answered yet was sent.
    private var statusSince: Date?
    private var statusWanted = false
    private var ownCurrent = false
    private var ended: PreserveError?
    private var stopped = false
    private let wake = DispatchSemaphore(value: 0)
    private let outbox = DispatchQueue(label: "de.c-it-work.procession.preserve.app.outbox")

    public init(
        socketPath: String, retry: TimeInterval = 3, answerWithin: TimeInterval = 30,
        publish: @escaping @Sendable (PreserveState) -> Void
    ) {
        self.socketPath = socketPath
        self.retry = retry
        self.answerWithin = answerWithin
        self.publish = publish
    }

    public func start() {
        let thread = Thread { [self] in run() }
        thread.name = "preserve session"
        thread.start()
    }

    public func stop() {
        locked {
            stopped = true
            main?.close()
            browse?.close()
        }
        wake.signal()
    }

    /// Asks `status` again now; where preserve is down, tries to connect now.
    public func refresh() {
        let current: Int? = locked { main != nil && ended == nil ? generation : nil }
        if let current {
            askStatus(current)
        } else {
            wake.signal()
        }
    }

    public func dismissFailure() { change { $0.lastFailure = nil } }

    // What the app can ask for. Nothing here approves anything.

    public func backUp(_ pair: PreservePair) {
        tell("backup", ["source": .string(pair.source.raw), "target": .string(pair.target.raw)])
    }

    /// One backup for each declared pair, one after the other.
    public func backUpAll() {
        begin { $0.pairs.map { .backup($0.pair) } }
    }

    /// The repository of each target that has a pair is made where it is not there, then each pair is backed up.
    public func firstBackup() {
        begin { status in
            let pairs = status.pairs.map { $0.pair }
            var targets: [Escaped] = []
            for pair in pairs where !targets.contains(pair.target) { targets.append(pair.target) }
            return targets.map { .reprovision($0) } + pairs.map { .backup($0) }
        }
    }

    /// Ends a job; with a job of a run, or the one a run waits for, the rest of that run is not asked for.
    public func cancel(_ job: String) {
        change {
            if $0.run.current == job || $0.run.jobs.contains(job) { $0.run.waiting = [] }
        }
        tell("cancel", ["job": .string(job)])
    }

    public func prune(_ target: Escaped) { tell("prune", ["target": .string(target.raw)]) }

    /// `check` and `verify` read the repository back and so may wait behind the question.
    public func check(_ target: Escaped) { tellReading("check", target) }

    public func verify(_ target: Escaped) { tellReading("verify", target) }

    // What is backed up. Each change names the `revision` of the part the app shows; where another front end or the
    // person's own hand was first, preserve refuses and the app shows what is now.

    /// The folder `path` as one more source, named after it. Only a folder in the person's home is taken.
    public func addSource(folder path: String) {
        guard let settings = locked({ state.status?.settings }) else { return }
        let name = SourceNames.name(for: path, avoiding: settings.sources.list.map { $0.name.raw })
        tell(
            "sources.add",
            ["name": .string(name), "path": .string(Outside.escape(path)), "base": .string(settings.sources.revision)])
    }

    public func removeSource(_ name: Escaped) {
        guard let settings = locked({ state.status?.settings }) else { return }
        tell("sources.remove", ["name": .string(name.raw), "base": .string(settings.sources.revision)])
    }

    /// Back to the default: the person's home.
    public func resetSources() {
        guard let settings = locked({ state.status?.settings }) else { return }
        tell("sources.reset", ["base": .string(settings.sources.revision)])
    }

    /// The whole of the person's own list of what is left out, one line each.
    public func setExcludes(_ lines: [String]) {
        guard let settings = locked({ state.status?.settings }) else { return }
        tell(
            "excludes.set", ["lines": .array(lines.map { .string($0) }), "base": .string(settings.excludes.revision)])
    }

    /// Back to the built-in list.
    public func resetExcludes() {
        guard let settings = locked({ state.status?.settings }) else { return }
        tell("excludes.reset", ["base": .string(settings.excludes.revision)])
    }

    // When it is backed up and how long snapshots are kept; each change names the `revision` it saw.

    /// The schedule, in seconds; `idleFor` 0 waits for no quiet moment.
    public func setSchedule(every: Int64, maxAge: Int64, idleFor: Int64, externalPower: Bool) {
        guard let schedule = locked({ state.status?.settings?.schedule }) else { return }
        tell(
            "schedule.set",
            [
                "every": .int(every), "max_age": .int(maxAge), "idle_for": .int(idleFor),
                "external_power": .bool(externalPower), "base": .string(schedule.revision),
            ])
    }

    /// Back to the schedule a Mac has where the person sets none.
    public func resetSchedule() {
        guard let schedule = locked({ state.status?.settings?.schedule }) else { return }
        tell("schedule.reset", ["base": .string(schedule.revision)])
    }

    public func setRetention(_ rules: RetentionRules) {
        guard let retention = locked({ state.status?.settings?.retention }) else { return }
        tell("retention.set", ["rules": rules.json, "base": .string(retention.revision)])
    }

    /// Back to the standard retention.
    public func resetRetention() {
        guard let retention = locked({ state.status?.settings?.retention }) else { return }
        tell("retention.reset", ["base": .string(retention.revision)])
    }

    /// The only answer the app can give to a question.
    public func decline(_ question: String) { tell("decline", ["question": .string(question)]) }

    // Reading a repository. Each of these waits; never on the thread that draws.

    /// Every snapshot of `target`, the oldest first.
    public func snapshots(_ target: Escaped) throws -> [PreserveSnapshotRecord] {
        var all: [PreserveSnapshotRecord] = []
        var cursor = JSONValue.null
        repeat {
            var args: [String: JSONValue] = ["target": .string(target.raw)]
            if !cursor.isNull { args["cursor"] = cursor }
            let page = try reader().ask("snapshots", args, within: Self.reading)
            all += try items(page["snapshots"], "snapshots", PreserveSnapshotRecord.init)
            cursor = page["next"]
        } while !cursor.isNull && all.count < 20_000
        return all
    }

    /// How many snapshots of the site's repository a prune by `rules` would forget and keep. It lists the snapshots and
    /// reads no contents.
    public func previewRetention(_ rules: RetentionRules) throws -> RetentionPreview {
        try RetentionPreview(try reader().ask("retention.preview", ["rules": rules.json], within: Self.reading))
    }

    /// A page of the directory `path` of a snapshot; `cursor` is the `next` of the page before.
    public func list(_ target: Escaped, snapshot: String, path: String, cursor: String? = nil) throws -> PreserveListing {
        var args: [String: JSONValue] = [
            "target": .string(target.raw), "snapshot": .string(snapshot), "path": .string(path),
        ]
        if let cursor { args["cursor"] = .string(cursor) }
        let page = try reader().ask("ls", args, within: Self.reading)
        guard let id = page["snapshot"].string else { throw PreserveError.badAnswer("ls without snapshot") }
        return PreserveListing(
            snapshot: id, entries: try items(page["entries"], "entries") { try PreserveEntry($0, in: path) },
            next: page["next"].string)
    }

    /// The first 64 KiB of a file of a snapshot.
    public func preview(_ target: Escaped, snapshot: String, path: Escaped) throws -> PreservePreview {
        let answer = try reader().ask(
            "read",
            [
                "target": .string(target.raw), "snapshot": .string(snapshot), "path": .string(path.raw),
                "offset": .int(0), "length": .int(PreservePreview.most),
            ], within: Self.reading)
        guard let size = answer["size"].int, let data = answer["data"].string.flatMap({ Data(base64Encoded: $0) })
        else { throw PreserveError.badAnswer("read without data") }
        return PreservePreview(bytes: Array(data), size: size)
    }

    /// Asks preserve to write one entry of a snapshot to `destination`, a path of this machine as the system has it.
    /// The job's name; the session remembers where it writes.
    @discardableResult
    public func restore(_ target: Escaped, snapshot: String, path: Escaped, to destination: String) throws -> String {
        let answer = try reader().ask(
            "restore",
            [
                "target": .string(target.raw), "snapshot": .string(snapshot), "paths": .array([.string(path.raw)]),
                // A path of a request is in the escaped form, this one too.
                "destination": .string(Outside.escape(destination)),
            ], within: Self.reading)
        guard let job = answer["job"].string else { throw PreserveError.badAnswer("restore without job") }
        change { $0.destinations[job] = destination }
        return job
    }

    /// Closes the connection that reads: preserve lets the repository go, and the next read asks again.
    public func endBrowsing() {
        locked {
            browse?.close()
            browse = nil
        }
    }

    /// Where a failure of one of the reads is to be said above everything.
    public func report(_ what: String, _ error: Error) {
        let words = (error as? PreserveError).map { Words.error($0) } ?? "\(error)"
        change { $0.lastFailure = "\(what): \(words)" }
    }

    // The thread of the session.

    private func run() {
        while !locked({ stopped }) {
            var why = PreserveError.dropped
            do {
                why = try follow()
            } catch let error as PreserveError {
                why = error
            } catch {
                why = .badAnswer("\(error)")
            }
            locked {
                generation += 1
                main?.close()
                main = nil
            }
            if locked({ stopped }) { return }
            change {
                var empty = PreserveState()
                empty.link = .down(why)
                empty.lastFailure = $0.lastFailure
                empty.destinations = $0.destinations
                $0 = empty
            }
            _ = wake.wait(timeout: .now() + retry)
        }
    }

    /// One connection, from the first question until it ends: why it ended.
    private func follow() throws -> PreserveError {
        let connection = try PreserveConnection(socketPath: socketPath, within: answerWithin)
        let current: Int = locked {
            generation += 1
            main = connection
            ended = nil
            statusSeq = 0
            statusAsked = false
            statusSince = nil
            statusWanted = false
            if stopped { connection.close() }
            return generation
        }
        connection.listen(
            event: { [weak self] message in self?.take(message, current) },
            ended: { [weak self] why in
                guard let self else { return }
                self.locked {
                    if current == self.generation { self.ended = why }
                }
                self.wake.signal()
            })
        var topics = ["health", "targets"]
        for (word, topic) in [
            ("jobs", "jobs"), ("schedule", "schedule"), ("questions", "questions"), ("settings", "settings"),
        ]
        where connection.can.contains(word) {
            topics.append(topic)
        }
        // Subscribed before the state is read: a change made in between comes as an event.
        _ = try connection.ask("subscribe", ["topics": .array(topics.map { .string($0) })], within: answerWithin)
        askStatus(current)
        while true {
            // Woken at the latest where the answer to `status` is due.
            let due = locked { statusSince.map { max(0.01, answerWithin + $0.timeIntervalSinceNow) } }
            let timedOut = wake.wait(timeout: .now() + min(due ?? Self.again, Self.again)) == .timedOut
            let (why, stop, late) = locked {
                (ended, stopped, statusSince.map { -$0.timeIntervalSinceNow >= answerWithin } ?? false)
            }
            if let why { return why }
            if stop { return .dropped }
            if late { return .timedOut }
            if timedOut { askStatus(current) }
        }
    }

    private func askStatus(_ current: Int) {
        let connection: PreserveConnection? = locked {
            guard current == generation else { return nil }
            if statusAsked {
                statusWanted = true
                return nil
            }
            statusAsked = true
            statusSince = Date()
            return main
        }
        connection?.send("status") { [weak self] result in
            self?.takeStatus(result, current)
        }
    }

    private func takeStatus(_ result: Result<JSONValue, PreserveError>, _ current: Int) {
        var again = false
        locked {
            guard current == generation else { return }
            statusAsked = false
            statusSince = nil
            again = statusWanted
            statusWanted = false
            do {
                let value = try result.get()
                let status = try PreserveStatus(value)
                statusSeq = value["seq"].int ?? 0
                change {
                    $0.status = status
                    $0.link = .connected
                }
            } catch let error as PreserveError {
                if case .refused = error {
                    // preserve answers and cannot say how things stand.
                    change {
                        $0.status = nil
                        $0.link = .down(error)
                    }
                } else {
                    main?.close()
                }
            } catch {
                main?.close()
            }
        }
        if again { askStatus(current) }
        advance()
    }

    private func take(_ message: JSONValue, _ current: Int) {
        var statusAgain = false
        locked {
            guard current == generation, var status = state.status, let seq = message["seq"].int, seq > statusSeq
            else { return }
            do {
                switch message["topic"].string {
                case "jobs":
                    upsert(&status.jobs, try PreserveJob(message["job"]))
                case "health":
                    // The event carries the pair or the target; how the whole stands is preserve's to judge.
                    if !message["pair"].isNull {
                        upsert(&status.pairs, try PreservePairHealth(message["pair"]))
                    } else {
                        upsert(&status.targetHealth, try PreserveTargetHealth(message["target"]))
                    }
                    statusAgain = true
                case "targets":
                    upsert(&status.targets, try PreserveTarget(message["target"]))
                case "schedule":
                    status.schedule = try PreserveSchedule(message["schedule"])
                case "settings":
                    status.settings = try PreserveSettings(message["settings"])
                case "questions":
                    let question = try PreserveQuestion(message["question"])
                    if question.closed == nil {
                        upsert(&status.questions, question)
                    } else {
                        status.questions.removeAll { $0.id == question.id }
                    }
                default:
                    statusAgain = true
                }
                change { $0.status = status }
            } catch {
                main?.close()
            }
        }
        if statusAgain { askStatus(current) }
        advance()
    }

    private func upsert<T: Identifiable>(_ all: inout [T], _ one: T) {
        if let at = all.firstIndex(where: { $0.id == one.id }) {
            all[at] = one
        } else {
            all.append(one)
        }
    }

    // The requests that are answered at once.

    private func tell(_ type: String, _ args: [String: JSONValue]) {
        let connection = locked { main }
        change { $0.lastFailure = nil }
        guard let connection else { return report(Words.request(type), PreserveError.notRunning) }
        connection.send(type, args) { [weak self] result in
            if case .failure(let error) = result { self?.failed(type, error) }
        }
    }

    private func tellReading(_ type: String, _ target: Escaped) {
        change { $0.lastFailure = nil }
        DispatchQueue.global().async { [self] in
            do {
                try reader().send(type, ["target": .string(target.raw)]) { [weak self] result in
                    if case .failure(let error) = result { self?.failed(type, error) }
                }
            } catch {
                report(Words.request(type), error)
            }
        }
    }

    private func failed(_ type: String, _ error: PreserveError) {
        locked {
            var words = Words.error(error)
            if case .refused(_, _, let job?) = error, let held = state.status?.job(job) {
                words += " It is the \(Words.jobKind(held.kind)) of \(held.target.shown) (see Jobs)."
            }
            change { $0.lastFailure = "\(Words.request(type)): \(words)" }
        }
    }

    // The run of several jobs.

    private func begin(_ steps: (PreserveStatus) -> [PreserveRun.Step]) {
        locked {
            guard let status = state.status, !state.run.isGoing else { return }
            let waiting = steps(status).filter { step in
                if case .reprovision = step { return status.can("reprovision") }
                return status.can("backup")
            }
            change {
                $0.lastFailure = nil
                $0.run = PreserveRun()
                $0.run.waiting = waiting
            }
        }
        advance()
    }

    /// Takes the run as far as it can go now.
    private func advance() {
        var next: (PreserveConnection, PreserveRun.Step, Int)?
        locked {
            guard let status = state.status, let main else { return }
            if let id = state.run.current {
                // A job just accepted is not listed yet: its first event follows the answer, others may come before it.
                guard let job = status.job(id), job.isFinished else { return }
                let own = ownCurrent
                change {
                    $0.run.current = nil
                    // A repository that could not be made takes no backup, and a cancelled job ends the run.
                    if own, job.outcome == "cancelled" || (job.kind == "reprovision" && job.outcome != "ok") {
                        $0.run.waiting = []
                    }
                }
            }
            guard !state.run.asking, let step = state.run.waiting.first else { return }
            change { $0.run.asking = true }
            next = (main, step, generation)
        }
        guard let (connection, step, current) = next else { return }
        let type: String
        let args: [String: JSONValue]
        switch step {
        case .reprovision(let target):
            type = "reprovision"
            args = ["target": .string(target.raw)]
        case .backup(let pair):
            type = "backup"
            args = ["source": .string(pair.source.raw), "target": .string(pair.target.raw)]
        }
        connection.send(type, args) { [weak self] result in
            self?.answered(step, result, current)
        }
    }

    private func answered(_ step: PreserveRun.Step, _ result: Result<JSONValue, PreserveError>, _ current: Int) {
        locked {
            guard current == generation else { return }
            change { $0.run.asking = false }
            // A cancel may have ended the run while the step was asked for.
            let still = state.run.waiting.first == step
            switch result {
            case .success(let value):
                guard let job = value["job"].string else { return change { $0.run.waiting = [] } }
                ownCurrent = true
                change {
                    if still { $0.run.waiting.removeFirst() }
                    $0.run.jobs.append(job)
                    $0.run.current = job
                }
            case .failure(.refused("busy", _, let holder?)):
                // Another job holds the repository: ask again when it has ended.
                ownCurrent = false
                change { $0.run.current = holder }
            case .failure(let error):
                failed(step.type, error)
                change { $0.run.waiting = [] }
            }
        }
        // The answer comes before the first event about its job. The holder of a busy answer may have ended already.
        let ended = locked { () -> Bool in
            guard !ownCurrent, let id = state.run.current else { return state.run.current == nil }
            return state.status?.job(id)?.isFinished ?? false
        }
        if ended { advance() }
    }

    // The connection that reads.

    private func reader() throws -> PreserveConnection {
        opening.lock()
        defer { opening.unlock() }
        if let open = locked({ browse }), open.isOpen { return open }
        let connection = try PreserveConnection(socketPath: socketPath)
        connection.listen(event: { _ in }, ended: { _ in })
        locked {
            browse = connection
            if stopped { connection.close() }
        }
        return connection
    }

    // The state.

    private func locked<T>(_ body: () throws -> T) rethrows -> T {
        lock.lock()
        defer { lock.unlock() }
        return try body()
    }

    private func change(_ body: (inout PreserveState) -> Void) {
        locked {
            let before = state
            body(&state)
            guard state != before else { return }
            let copy = state
            outbox.async { [publish] in publish(copy) }
        }
    }
}

extension PreserveRun.Step {
    var type: String {
        switch self {
        case .reprovision: return "reprovision"
        case .backup: return "backup"
        }
    }
}
