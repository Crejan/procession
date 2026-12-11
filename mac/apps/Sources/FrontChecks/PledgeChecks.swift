import Foundation
import PledgeModel
import SocketClient
#if canImport(Darwin)
import Darwin
#else
import Glibc
#endif

/// The session against a real `pledge serve` of the development form (keys in files, questions on its standard input),
/// with a state and a socket directory of this run: never the person's.
func pledgeChecks(pledge: String, scratch: String) {
    Harness.check("the_app_follows_a_real_pledge_through_keys_programs_delegations_and_the_record") {
        let state = scratch + "/state"
        try FileManager.default.createDirectory(
            atPath: state, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        // pledge takes a settings file only where nobody else can write it.
        guard FileManager.default.createFile(
            atPath: state + "/config.json", contents: Data(#"{"person":"tester"}"#.utf8),
            attributes: [.posixPermissions: 0o600])
        else { throw CheckFailed("config.json cannot be written") }
        var serve = try Serve(pledge: pledge, scratch: scratch)
        defer { serve.stop() }

        let seen = Seen()
        // A window of three entries, so that the record is read in parts.
        let session = PledgeSession(socketPath: serve.controlSocket, window: 3, retry: 0.2) { seen.put($0) }
        session.start()
        defer { session.stop() }
        let first = try seen.wait("connected") { $0.link == .connected }
        for command in [
            "keys.list", "keys.create", "keys.retire", "programs.list", "programs.admit", "programs.block",
            "programs.forget", "agents.list", "agents.withdraw", "record", "events.subscribe",
        ] {
            expect(first.can(command), "this pledge does not offer \(command)")
        }
        expect(first.status?.protectsNothing != nil, "the development form says that it protects nothing")
        expectEqual(first.keys, [])
        expectEqual(first.unread, [:])

        // What widens waits for the person's answer at pledge; the app only asks.
        session.perform(.createSharedKey)
        try serve.answer("yes")
        let keyed = try seen.wait("the shared key") { $0.keys.count == 1 && $0.waiting.isEmpty }
        let shared = keyed.keys[0]
        expectEqual(shared.purpose.raw, "shared")
        expectEqual(shared.presence, .pledge)
        expect(shared.own && !shared.ended, "own and usable")
        expect(shared.publicLine.raw.hasPrefix("ssh-ed25519 "), shared.publicLine.raw)

        session.perform(.admit(Outside("/usr/bin/one")))
        try serve.answer("no")
        let refused = try seen.wait("the refusal") { $0.lastFailure != nil && $0.waiting.isEmpty }
        expect(refused.lastFailure?.contains("declined") == true, refused.lastFailure ?? "")
        expectEqual(refused.programs, [])

        // A change another client makes arrives by itself.
        _ = try PledgeControl(socketPath: serve.controlSocket).call(
            "programs.block", ["program": .string("/usr/bin/two")], within: hangGuard)
        let blocked = try seen.wait("the block made elsewhere") { !$0.programs.isEmpty }
        expectEqual(blocked.programs.map { $0.program.raw }, ["/usr/bin/two"])
        expectEqual(blocked.programs.first?.standing, .blocked)
        session.perform(.forget(Outside("/usr/bin/two")))
        try serve.answer("yes")
        _ = try seen.wait("the block forgotten") { $0.programs.isEmpty && $0.waiting.isEmpty }
        session.perform(.admit(Outside("/usr/bin/one")))
        try serve.answer("yes")
        _ = try seen.wait("admitted") { $0.programs.first?.standing == .admitted && $0.waiting.isEmpty }

        // A delegation, issued as a person does it.
        let control = PledgeControl(socketPath: serve.controlSocket)
        let key = Background {
            _ = try control.call("keys.create", ["purpose": .string("delegation")], within: hangGuard)
        }
        try serve.answer("yes")
        try key.wait()
        let started = try serve.command([
            "agents", "start", "--groups", "admins", "--service", "mac.example/probe=http://127.0.0.1:8443/mcp",
            "--output", scratch + "/bundle",
        ])
        try serve.answer("yes")
        try started.wait()
        let delegated = try seen.wait("the delegation") { $0.delegations.count == 1 }
        let delegation = delegated.delegations[0]
        expectEqual(delegation.state, .active)
        expectEqual(delegation.person.raw, "tester")
        expectEqual(delegation.groups.map { $0.raw }, ["admins"])
        expectEqual(delegation.services.map { $0.raw }, ["probe@mac.example"])
        expect(delegation.validUntil != nil, "valid until")
        session.perform(.withdraw(delegation.delegation))
        _ = try seen.wait("withdrawn") { $0.delegations.first?.state == .withdrawn && $0.waiting.isEmpty }

        session.perform(.retireKey(shared.fingerprint))
        try serve.answer("yes")
        _ = try seen.wait("the key retired") { snapshot in
            !snapshot.keys.contains { $0.id == shared.id } && snapshot.waiting.isEmpty
        }

        // The record: what the app holds is what the file holds, in order and with no hole.
        let file = try recordFile(state)
        let live = try seen.wait("every entry") { $0.record.last == file.last?.seq }
        let held = live.record.entries
        expectEqual(held.map { $0.seq }, Array(held[0].seq...held[held.count - 1].seq), "no hole")
        for entry in held { expectEqual(entry.value, file[Int(entry.seq) - 1].value, "entry \(entry.seq)") }
        expectEqual(live.record.breaksTotal, 0)

        // A session that starts now reads the last three entries, and older ones when asked.
        let later = Seen()
        let second = PledgeSession(socketPath: serve.controlSocket, window: 3, retry: 0.2) { later.put($0) }
        second.start()
        defer { second.stop() }
        let tail = try later.wait("the second session") { $0.link == .connected }
        expectEqual(tail.record.entries.map { $0.seq }, file.suffix(3).map { $0.seq })
        expect(tail.record.hasOlder, "there are older entries")
        second.readOlderRecord()
        let more = try later.wait("older entries") { $0.record.entries.count > 3 }
        expectEqual(more.record.entries.map { $0.seq }, file.suffix(6).map { $0.seq })
        second.stop()

        // A part pledge will not give is said to be missing, and the rest goes on: its record cannot be read.
        try FileManager.default.setAttributes([.posixPermissions: 0], ofItemAtPath: state + "/record.jsonl")
        let without = Seen()
        let third = PledgeSession(socketPath: serve.controlSocket, window: 3, retry: 0.2) { without.put($0) }
        third.start()
        defer { third.stop() }
        let partial = try without.wait("connected without the record") { $0.link == .connected }
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: state + "/record.jsonl")
        expect(partial.missing("record") != nil, "the record is said to be missing")
        expectEqual(partial.record.entries.count, 0)
        expectEqual(partial.programs.map { $0.program.raw }, ["/usr/bin/one"])
        third.refresh()
        _ = try without.wait("the record read again") { $0.link == .connected && $0.record.entries.count == 3 && $0.unread.isEmpty }
        third.stop()

        // pledge ends: nothing old is shown as the present. pledge starts again: the app is back.
        serve.stop()
        let down = try seen.wait("down") { if case .down = $0.link { return true } else { return false } }
        expect(down.status == nil && down.programs.isEmpty && down.record.entries.isEmpty, "nothing stale")
        serve = try Serve(pledge: pledge, scratch: scratch)
        let again = try seen.wait("back") { $0.link == .connected }
        expectEqual(again.programs.map { $0.program.raw }, ["/usr/bin/one"])
        expectEqual(again.record.last, try recordFile(state).last?.seq)
    }
}

private func recordFile(_ state: String) throws -> [RecordEntry] {
    let text = try String(contentsOfFile: state + "/record.jsonl", encoding: .utf8)
    return try text.split(separator: "\n").map { line in
        guard let entry = RecordEntry(try JSONValue.parse(Data(line.utf8))) else { throw CheckFailed("no entry") }
        return entry
    }
}

/// The snapshots a session publishes.
private final class Seen: @unchecked Sendable {
    private let condition = NSCondition()
    private var latest = PledgeSnapshot()

    func put(_ snapshot: PledgeSnapshot) {
        condition.lock()
        latest = snapshot
        condition.broadcast()
        condition.unlock()
    }

    func wait(_ what: String, until holds: (PledgeSnapshot) -> Bool) throws -> PledgeSnapshot {
        let hangGuardAt = hangGuardDate()
        condition.lock()
        defer { condition.unlock() }
        while !holds(latest) {
            if !condition.wait(until: hangGuardAt) {
                throw CheckFailed("waited for \(what): link \(latest.link), failure \(latest.lastFailure ?? "none")")
            }
        }
        return latest
    }
}

/// Work on another thread, because it waits for an answer given on this one.
private final class Background: @unchecked Sendable {
    private let done = DispatchSemaphore(value: 0)
    private var error: Error?

    init(_ body: @escaping @Sendable () throws -> Void) {
        DispatchQueue.global().async {
            do { try body() } catch { self.error = error }
            self.done.signal()
        }
    }

    func wait() throws {
        guard done.wait(timeout: hangGuardTime()) == .success else { throw CheckFailed("did not end") }
        if let error { throw error }
    }
}

/// One `pledge serve` with directories of this run.
private final class Serve: @unchecked Sendable {
    let controlSocket: String
    private let pledge: String
    private let directories: [String]
    private let environment: [String: String]
    private let process = Process()
    private let input = Pipe()
    private let output = Pipe()
    private let condition = NSCondition()
    private var said = ""
    private var answered = 0

    init(pledge: String, scratch: String) throws {
        self.pledge = pledge
        directories = ["--state-dir", scratch + "/state", "--socket-dir", scratch + "/s"]
        controlSocket = scratch + "/s/control.sock"
        // A home of this run: no known_hosts and nothing else of the person's.
        environment = ["HOME": scratch, "PATH": "/usr/bin:/bin", "TMPDIR": scratch]
        process.executableURL = URL(fileURLWithPath: pledge)
        process.arguments = ["serve"] + directories
        process.environment = environment
        process.standardInput = input
        process.standardOutput = output
        process.standardError = output
        try process.run()
        let reading = output.fileHandleForReading
        Thread {
            while true {
                let data = reading.availableData
                if data.isEmpty { return }
                self.condition.lock()
                self.said += String(decoding: data, as: UTF8.self)
                self.condition.broadcast()
                self.condition.unlock()
            }
        }.start()
        try waitFor("pledge: serving") { $0.contains("pledge: serving") }
    }

    private func waitFor(_ what: String, _ holds: (String) -> Bool) throws {
        let hangGuardAt = hangGuardDate()
        condition.lock()
        defer { condition.unlock() }
        while !holds(said) {
            if !condition.wait(until: hangGuardAt) { throw CheckFailed("pledge serve did not say \(what): \(said)") }
        }
    }

    /// Waits for the next question and answers it.
    func answer(_ word: String) throws {
        answered += 1
        let wanted = answered
        try waitFor("question \(wanted)") { $0.components(separatedBy: "[y/N]").count - 1 >= wanted }
        input.fileHandleForWriting.write(Data((word + "\n").utf8))
    }

    /// The command line of the same pledge, with this run's directories.
    func command(_ arguments: [String]) throws -> Background {
        let run = Process()
        run.executableURL = URL(fileURLWithPath: pledge)
        run.arguments = arguments + directories
        run.environment = environment
        run.standardOutput = FileHandle.nullDevice
        try run.run()
        return Background {
            run.waitUntilExit()
            if run.terminationStatus != 0 { throw CheckFailed("\(arguments) ended \(run.terminationStatus)") }
        }
    }

    func stop() {
        guard process.isRunning else { return }
        process.terminate()
        let ended = Background { [process] in process.waitUntilExit() }
        if (try? ended.wait()) == nil {
            _ = kill(process.processIdentifier, SIGKILL)
            // Gone before the next pledge serve takes its directories.
            _ = try? ended.wait()
        }
    }
}
