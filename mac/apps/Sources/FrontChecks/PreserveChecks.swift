import Foundation
import PreserveModel
import SocketClient
#if canImport(Darwin)
import Darwin
#else
import Glibc
#endif

/// The session against a real `preserve serve` with the engine, over a repository, a source and a socket of this run:
/// never the person's. Not on a Mac: a Mac's preserve takes no local target, only the site's.
func preserveChecks(preserve: String, scratch: String) {
    Harness.check("names_from_preserve_are_shown_and_sent_back_as_the_command_line_writes_them") {
        let world = try World(preserve: preserve, root: scratch + "/n")
        // A backslash, bytes that are no UTF-8, a mark that turns the text around, and a directory with a backslash.
        let files: [([UInt8], String)] = [
            (Array(#"back\slash"#.utf8), "one\n"),
            (Array("raw".utf8) + [0xFF], "two\n"),
            (Array("turned\u{202e}txt".utf8), "three\n"),
            (Array(#"dir\x"#.utf8) + Array("/inner".utf8), "four\n"),
        ]
        guard mkdir(world.source + #"/dir\x"#, 0o755) == 0 else { throw CheckFailed("no directory") }
        for (name, text) in files { try write(world.source, name, Array(text.utf8)) }
        let daemon = try world.serve()
        defer { daemon.stop() }
        let seen = PreserveSeen()
        let session = PreserveSession(socketPath: world.socket, retry: 0.2) { seen.put($0) }
        session.start()
        defer { session.stop() }
        _ = try seen.wait("connected") { $0.link == .connected }
        session.firstBackup()
        _ = try seen.wait("the first backup") { backedUp($0) }

        let target = Escaped("good")
        guard let snapshot = try session.snapshots(target).last else { throw CheckFailed("no snapshot") }
        expectEqual(snapshot.start, world.source)
        let listing = try session.list(target, snapshot: snapshot.id, path: snapshot.start)
        let written = try world.listed(snapshot.id, world.source)
        expectEqual(listing.entries.map { $0.name.shown }, written, "the names, as the command line writes them")
        expectEqual(listing.entries.count, 4)

        // Each name, handed back as it came, reaches its entry.
        var contents: [String] = []
        for entry in listing.entries {
            if entry.isDirectory {
                let inner = try session.list(target, snapshot: snapshot.id, path: entry.path.raw)
                expectEqual(inner.entries.map { $0.name.shown }, ["inner"])
                for below in inner.entries {
                    contents.append(try session.preview(target, snapshot: snapshot.id, path: below.path).text ?? "")
                }
            } else {
                contents.append(try session.preview(target, snapshot: snapshot.id, path: entry.path).text ?? "")
            }
        }
        expectEqual(contents.sorted(), ["four\n", "one\n", "three\n", "two\n"])
    }

    Harness.check("the_app_follows_a_real_preserve_through_status_jobs_and_a_restore") {
        let world = try World(preserve: preserve, root: scratch + "/f")
        try write(world.source, Array("note".utf8), Array("kept\n".utf8))
        // Large enough that a restore of it is still writing when the next request arrives.
        var noise: UInt64 = 0x2545_f491_4f6c_dd1d
        let big: [UInt8] = (0..<(6 * 1024 * 1024)).map { _ in
            noise ^= noise << 13
            noise ^= noise >> 7
            noise ^= noise << 17
            return UInt8(truncatingIfNeeded: noise >> 24)
        }
        try write(world.source, Array("big".utf8), big)
        var daemon = try world.serve()
        defer { daemon.stop() }
        let seen = PreserveSeen()
        let session = PreserveSession(socketPath: world.socket, retry: 0.2) { seen.put($0) }
        session.start()
        defer { session.stop() }

        let first = try seen.wait("connected") { $0.link == .connected }
        for word in ["jobs", "backup", "reprovision", "prune", "browse", "restore", "check", "verify"] {
            expect(first.can(word), "this preserve does not say \(word)")
        }
        expectEqual(first.status?.jobs.count, 0)
        expectEqual(first.status?.pairs.map { $0.freshness }, ["stale"])
        expectEqual(first.status?.exitCode, 2)
        expectEqual(first.status?.fileAccess, nil)
        expect(first.status?.schedule == nil, "no schedule is configured")
        try sameAsFresh(world, seen, "at the start")

        // The repository is made, then the pair is backed up: the second only once the first has ended.
        session.firstBackup()
        let backed = try seen.wait("the first backup") { backedUp($0) }
        expectEqual(backed.lastFailure, nil)
        expectEqual(backed.run.jobs.compactMap { backed.status?.job($0)?.kind }, ["reprovision", "backup"])
        expectEqual(backed.run.jobs.first.flatMap { backed.status?.job($0)?.repository }, "initialised")
        _ = try seen.wait("in order") { $0.status?.exitCode == 0 }
        try sameAsFresh(world, seen, "after the backup")

        let target = Escaped("good")
        session.check(target)
        _ = try seen.wait("the check") { state in
            state.status?.targetHealth.first?.check?.result == "ok"
                && state.status?.jobs.contains { $0.kind == "check" && $0.isFinished } == true
        }
        try sameAsFresh(world, seen, "after the check")

        guard let snapshot = try session.snapshots(target).last else { throw CheckFailed("no snapshot") }
        let source = Escaped(snapshot.start)
        // A destination with a backslash: it goes out in the escaped form, as every path of a request.
        let out = world.root + #"/out\1"#
        let job = try session.restore(target, snapshot: snapshot.id, path: source, to: out)
        let restored = try seen.wait("the restore") { $0.status?.job(job)?.isFinished == true }
        expectEqual(restored.status?.job(job)?.outcome, "ok")
        expectEqual(restored.destinations[job], out)
        expectEqual(try String(contentsOfFile: out + "/note", encoding: .utf8), "kept\n")
        try sameAsFresh(world, seen, "after the restore")

        // There is no overwrite.
        do {
            try session.restore(target, snapshot: snapshot.id, path: source, to: out)
            Harness.fail("a second restore to the same place was taken")
        } catch let error as PreserveError {
            expectEqual(error, .refused(code: "refused", reason: "destination-exists", job: nil))
        }
        try sameAsFresh(world, seen, "after the refusal")

        // One restore writes at a time: the second waits, and a cancel ends it before it wrote a file.
        let writing = try session.restore(target, snapshot: snapshot.id, path: source, to: world.root + "/two")
        let waiting = try session.restore(target, snapshot: snapshot.id, path: source, to: world.root + "/three")
        session.cancel(waiting)
        let cancelled = try seen.wait("both restores ended") { state in
            state.status?.job(writing)?.isFinished == true && state.status?.job(waiting)?.isFinished == true
        }
        expectEqual(cancelled.status?.job(writing)?.outcome, "ok")
        expectEqual(cancelled.status?.job(waiting)?.outcome, "cancelled")
        expect(!FileManager.default.fileExists(atPath: world.root + "/three/note"), "the cancelled restore wrote")
        try sameAsFresh(world, seen, "after the cancel")

        // The app asks while another front end's backup holds the repository: it asks again when that has ended.
        let otherSeen = PreserveSeen()
        let other = PreserveSession(socketPath: world.socket, retry: 0.2) { otherSeen.put($0) }
        other.start()
        defer { other.stop() }
        _ = try otherSeen.wait("the other front end") { $0.link == .connected }
        let before = cancelled.status?.jobs.filter { $0.kind == "backup" }.count ?? 0
        try write(world.source, Array("more".utf8), big.map { ~$0 })
        guard let pair = cancelled.status?.pairs.first?.pair else { throw CheckFailed("no pair") }
        other.backUp(pair)
        _ = try seen.wait("the other's backup") { state in
            state.status?.jobs.filter { $0.kind == "backup" }.count == before + 1
        }
        session.backUpAll()
        let both = try seen.wait("both backups") { state in
            let backups = state.status?.jobs.filter { $0.kind == "backup" } ?? []
            return backups.count == before + 2 && backups.allSatisfy { $0.isFinished && $0.outcome == "ok" }
                && !state.run.isGoing
        }
        expectEqual(both.lastFailure, nil)
        expectEqual(both.run.jobs.count, 1)
        try sameAsFresh(world, seen, "after the two backups")

        // preserve ends: nothing old is shown as the present. It starts again, now with a schedule: the app is back.
        daemon.stop()
        let down = try seen.wait("down") { if case .down = $0.link { return true } else { return false } }
        expect(down.status == nil, "nothing stale")
        try world.configure(schedule: true)
        daemon = try world.serve()
        let again = try seen.wait("back") { $0.link == .connected && $0.status?.schedule?.pairs.first?.next != nil }
        expect(again.can("schedule"), "this preserve says it keeps a schedule")
        expectEqual(again.status?.schedule?.pairs.first?.state, "later")
        try sameAsFresh(world, seen, "after the restart")
    }
}

/// The run has ended and its backup was stored.
private func backedUp(_ state: PreserveState) -> Bool {
    !state.run.isGoing && state.run.jobs.last.flatMap { state.status?.job($0) }?.outcome == "ok"
        && state.run.jobs.last.flatMap { state.status?.job($0) }?.kind == "backup"
}

/// What the app holds comes to equal what a front end that connects now is told.
private func sameAsFresh(_ world: World, _ held: PreserveSeen, _ when: String) throws {
    let deadline = Date(timeIntervalSinceNow: 10)
    while true {
        let seen = PreserveSeen()
        let session = PreserveSession(socketPath: world.socket, retry: 0.2) { seen.put($0) }
        session.start()
        let fresh = try seen.wait("a fresh status") { $0.link == .connected }
        session.stop()
        let mine = held.now.status
        if mine == fresh.status { return }
        if Date() > deadline {
            Harness.fail("\(when): the app holds \(String(describing: mine)), preserve says \(String(describing: fresh.status))")
            return
        }
        usleep(100_000)
    }
}

private func write(_ directory: String, _ name: [UInt8], _ contents: [UInt8]) throws {
    // By bytes: a name need not be UTF-8.
    let path = Array((directory + "/").utf8) + name + [0]
    let descriptor = path.withUnsafeBytes { raw in
        open(raw.baseAddress!.assumingMemoryBound(to: CChar.self), O_WRONLY | O_CREAT | O_TRUNC, mode_t(0o644))
    }
    guard descriptor >= 0 else { throw CheckFailed("a file cannot be made: \(errno)") }
    defer { _ = close(descriptor) }
    var done = 0
    while done < contents.count {
        let count = contents.withUnsafeBytes { writeSome(descriptor, $0.baseAddress!.advanced(by: done), $0.count - done) }
        guard count > 0 else { throw CheckFailed("a file cannot be written: \(errno)") }
        done += count
    }
}

private func writeSome(_ descriptor: Int32, _ bytes: UnsafeRawPointer, _ count: Int) -> Int {
    #if canImport(Darwin)
    return Darwin.write(descriptor, bytes, count)
    #else
    return Glibc.write(descriptor, bytes, count)
    #endif
}

/// A configuration, a source and a repository of this run, with a throwaway password.
private struct World {
    let preserve: String
    let root: String
    var source: String { root + "/home" }
    var config: String { root + "/p-reserve.toml" }
    var socket: String { root + "/s/p-reserve.sock" }

    init(preserve: String, root: String) throws {
        self.preserve = preserve
        self.root = root
        let manager = FileManager.default
        try manager.createDirectory(atPath: root, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        try manager.createDirectory(atPath: source, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o755])
        guard manager.createFile(
            atPath: root + "/words", contents: Data("not-a-secret-of-anybody\n".utf8), attributes: [.posixPermissions: 0o600])
        else { throw CheckFailed("the password file cannot be written") }
        try configure(schedule: false)
    }

    func configure(schedule: Bool) throws {
        var text = """
            ledger = "\(root)/state/ledger.prom"
            [[source]]
            name = "home"
            path = "\(source)"
            [[target]]
            name = "good"
            repository = "\(root)/repository"
            password_file = "\(root)/words"
            [[pair]]
            source = "home"
            target = "good"

            """
        if schedule { text += "[schedule]\n" }
        guard FileManager.default.createFile(atPath: config, contents: Data(text.utf8), attributes: [.posixPermissions: 0o600])
        else { throw CheckFailed("the configuration cannot be written") }
    }

    private func program(_ arguments: [String]) -> Process {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: preserve)
        process.arguments = arguments
        // A home of this run and nothing else of the person's.
        process.environment = ["HOME": root, "PATH": "/usr/bin:/bin", "TMPDIR": root]
        return process
    }

    func serve() throws -> Daemon {
        let log = root + "/serve.log"
        _ = FileManager.default.createFile(atPath: log, contents: nil)
        let process = program(["serve", "--config", config, "--socket-dir", root + "/s"])
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle(forWritingAtPath: log)
        try process.run()
        let daemon = Daemon(process: process)
        let deadline = Date(timeIntervalSinceNow: 15)
        while (try? LineSocket.connecting(to: socket)) == nil {
            guard process.isRunning, Date() < deadline else {
                daemon.stop()
                throw CheckFailed("preserve serve did not come up: \((try? String(contentsOfFile: log, encoding: .utf8)) ?? "")")
            }
            usleep(20_000)
        }
        return daemon
    }

    /// The names `preserve ls --format json` writes for a directory of a snapshot.
    func listed(_ snapshot: String, _ path: String) throws -> [String] {
        let process = program(["ls", "good", snapshot, path, "--config", config, "--format", "json"])
        let output = Pipe()
        process.standardOutput = output
        try process.run()
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0, let entries = try JSONValue.parse(data)["entries"].array else {
            throw CheckFailed("preserve ls ended \(process.terminationStatus)")
        }
        return entries.compactMap { $0["name"].string }
    }
}

private final class Daemon {
    private let process: Process

    init(process: Process) { self.process = process }

    func stop() {
        guard process.isRunning else { return }
        process.terminate()
        let deadline = Date(timeIntervalSinceNow: 10)
        while process.isRunning && Date() < deadline { usleep(20_000) }
        if process.isRunning { _ = kill(process.processIdentifier, SIGKILL) }
        process.waitUntilExit()
    }
}

/// The states a session publishes.
private final class PreserveSeen: @unchecked Sendable {
    private let condition = NSCondition()
    private var latest = PreserveState()

    var now: PreserveState {
        condition.lock()
        defer { condition.unlock() }
        return latest
    }

    func put(_ state: PreserveState) {
        condition.lock()
        latest = state
        condition.broadcast()
        condition.unlock()
    }

    func wait(_ what: String, until holds: (PreserveState) -> Bool) throws -> PreserveState {
        let deadline = Date(timeIntervalSinceNow: 30)
        condition.lock()
        defer { condition.unlock() }
        while !holds(latest) {
            if !condition.wait(until: deadline) {
                let jobs = latest.status?.jobs.map { "\($0.kind) \($0.state) \($0.outcome ?? "-")" } ?? []
                throw CheckFailed(
                    "waited for \(what): link \(latest.link), failure \(latest.lastFailure ?? "none"), jobs \(jobs)")
            }
        }
        return latest
    }
}
