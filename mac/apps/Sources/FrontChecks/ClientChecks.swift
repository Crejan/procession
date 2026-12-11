import Foundation
import PledgeModel
import SocketClient
#if canImport(Darwin)
import Darwin
#else
import Glibc
#endif

/// The checks that need no daemon: what the app does with text, with a connection and with answers.
func clientChecks(scratch: String) {
    Harness.check("text_from_outside_is_shown_as_pledges_command_line_shows_it") {
        // The probe strings of p-ledge's `outside.rs`, and the form of `p_ermit::text::escape`.
        expectEqual(Outside("a\u{85}b").shown, "a\\u{85}b")
        expectEqual(Outside("a\u{9b}31mb").shown, "a\\u{9b}31mb")
        expectEqual(Outside("a\u{1b}[31mb").shown, "a\\u{1b}[31mb")
        expectEqual(Outside("a\u{202e}b").shown, "a\\u{202e}b")
        expectEqual(Outside("a\nb\u{2028}c\u{0}").shown, "a\\u{a}b\\u{2028}c\\u{0}")
        expectEqual(Outside("a\\u{202e}b").shown, "a\\\\u{202e}b", "a literal backslash")
        expectEqual(Outside("Ünïcode ✓ **bold**").shown, "Ünïcode ✓ **bold**")
        let entry = RecordEntry(
            .object([
                "seq": .int(1), "type": .string("event"), "event": .string("program-blocked"),
                "program": .string("/tmp/x\u{202e}y\n#2 approved"),
            ]))
        expectEqual(entry?.words, "event program-blocked program=/tmp/x\\u{202e}y\\u{a}#2 approved")
    }

    Harness.check("a_connection_closed_without_an_answer_is_not_pledge_not_running") {
        let path = scratch + "/l.sock"
        expectError(.notRunning, "no socket") { _ = try PledgeControl(socketPath: path).call("status", within: hangGuard) }
        // A release's pledge drops a program it does not admit before it reads anything.
        let dropping = try Listener(path: path) { connection in _ = close(connection) }
        defer { dropping.stop() }
        for _ in 0..<20 {
            expectError(.dropped, "dropped at once") {
                _ = try PledgeControl(socketPath: path).call(
                    "status", ["x": .string(String(repeating: "a", count: 60_000))], within: hangGuard)
            }
        }
    }

    Harness.check("an_answer_that_is_not_the_protocols_is_refused_and_never_read_as_ok") {
        let path = scratch + "/m.sock"
        let answers = Answers([
            #"{"schema_version":2,"type":"reply","ref":"1","result":"ok","data":{}}"#,
            #"{"schema_version":1,"type":"reply","ref":"2","result":"ok","data":{}}"#,
            #"{"schema_version":1,"type":"error","error":"malformed-line"}"#,
            "not json",
            #"{"schema_version":1,"type":"reply","ref":"1","result":"ok","data":""# + String(repeating: "a", count: PledgeControl.maxLine) + #""}"#,
            #"{"schema_version":1,"type":"reply","ref":"1","result":"error","error":"presence-denied"}"#,
        ])
        let listener = try Listener(path: path) { connection in
            var byte: UInt8 = 0
            while recv(connection, &byte, 1, 0) == 1 && byte != 0x0A {}
            // The client may leave in the middle of a long answer: no signal for that.
            answers.next().appending("\n").withCString { text in
                #if canImport(Darwin)
                var one: Int32 = 1
                _ = setsockopt(connection, SOL_SOCKET, SO_NOSIGPIPE, &one, socklen_t(MemoryLayout<Int32>.size))
                _ = send(connection, text, strlen(text), 0)
                #else
                _ = send(connection, text, strlen(text), Int32(MSG_NOSIGNAL))
                #endif
            }
            _ = close(connection)
        }
        defer { listener.stop() }
        let control = PledgeControl(socketPath: path)
        for wanted: PledgeError in [
            .badAnswer("another schema_version"), .badAnswer("no reply to the command"), .badAnswer("malformed-line"),
            .badAnswer("a line that is no JSON"), .transport(.lineTooLong), .refused("presence-denied"),
        ] {
            expectError(wanted, "\(wanted)") { _ = try control.call("status", within: hangGuard) }
        }
    }

    Harness.check("the_socket_directory_follows_pledges_own_rule") {
        let of = { (environment: [String: String]) in PledgeSockets.directory(environment: environment, user: 501) }
        expectEqual(of(["XDG_RUNTIME_DIR": "/run/u", "TMPDIR": "/t"]), "/run/u/pledge")
        expectEqual(of(["TMPDIR": "/var/folders/x/T/"]), "/var/folders/x/T/pledge")
        expectEqual(of(["XDG_RUNTIME_DIR": "", "TMPDIR": ""]), "/tmp/pledge-501")
        expectEqual(
            PledgeSockets.controlSocket(arguments: ["app", "--socket-dir", "/s"], environment: ["TMPDIR": "/t"]),
            "/s/control.sock")
    }

    Harness.check("the_record_held_has_every_entry_once_and_no_hole") {
        let entry = { (seq: Int64) in RecordEntry(.object(["seq": .int(seq), "type": .string("event")]))! }
        var book = RecordBook()
        let page = try RecordPage(
            .object([
                "entries": .array([5, 6, 7].map { entry($0).value }), "next": .null, "starts_at": .int(3),
                "breaks": .array([.object(["line": .int(2), "problem": .string("prev does not match")])]),
                "breaks_total": .int(1), "clock_back": .int(0),
            ]))
        book.take(page)
        book.take(page)
        expectEqual(book.entries.map { $0.seq }, [5, 6, 7])
        expectEqual(book.breaksTotal, 1, "a broken chain is kept to be shown")
        expect(book.hasOlder, "entries 3 and 4 are kept by pledge and not held")
        expect(book.take(entry(7)), "known")
        expect(book.take(entry(8)), "the next one")
        expect(!book.take(entry(10)), "9 is missing")
        expectEqual(book.last, 8, "the entry after the hole is not taken")
        expectEqual(RecordBook.after(last: 8, window: 500), 0)
        expectEqual(RecordBook.after(last: 900, window: 500), 400)
    }

    Harness.check("an_event_this_app_does_not_know_makes_every_list_old") {
        let stale = { (members: [String: JSONValue]) in
            Stale.after(RecordEntry(.object(members.merging(["seq": .int(1)]) { a, _ in a }))!)
        }
        expectEqual(stale(["type": .string("event"), "event": .string("something-new")]), Stale.all)
        expectEqual(stale(["type": .string("a-new-type")]), Stale.all)
        expectEqual(stale(["type": .string("signing-request")]), Stale())
        expect(stale(["type": .string("event"), "event": .string("program-blocked")]).contains(.programs), "programs")
        expect(stale(["type": .string("event"), "event": .string("key-retired")]).contains(.keys), "keys")
        expect(
            stale(["type": .string("event"), "event": .string("delegation-withdrawn")]).contains(.delegations),
            "delegations")
    }

    Harness.check("a_newer_pledge_still_reads_and_nothing_unknown_is_guessed") {
        let keys = try PledgeKey.list(
            .parse(Data(#"{"keys":[{"fingerprint":"SHA256:x","presence_by":"watch","new":[1]}],"new":true}"#.utf8)))
        expectEqual(keys.first?.presence, .other("watch"))
        expectEqual(keys.first?.own, false, "only pledge's word makes a key its own")
        let rules = try ProgramRule.list(.parse(Data(#"{"programs":[{"program":"p","state":"asked"}]}"#.utf8)))
        expectEqual(rules.first?.standing, .other("asked"))
        expectError(.badAnswer("keys.list without keys"), "no list is not an empty list") {
            _ = try PledgeKey.list(.object([:]))
        }
        expectError(.badAnswer("a rule without program"), "an item with no name") {
            _ = try ProgramRule.list(.parse(Data(#"{"programs":[{"state":"blocked"}]}"#.utf8)))
        }
        expectEqual(try JSONValue.parse(Data("[1,true,0,false]".utf8)), .array([.int(1), .bool(true), .int(0), .bool(false)]))
    }
}

func expectError(_ wanted: PledgeError, _ what: String, line: UInt = #line, _ body: () throws -> Void) {
    do {
        try body()
        Harness.fail("line \(line): \(what): no error, wanted \(wanted)")
    } catch let error as PledgeError {
        expectEqual(error, wanted, what, line: line)
    } catch {
        Harness.fail("line \(line): \(what): \(error)")
    }
}

private final class Answers: @unchecked Sendable {
    private var left: [String]
    private let lock = NSLock()
    init(_ answers: [String]) { left = answers }
    func next() -> String {
        lock.lock()
        defer { lock.unlock() }
        return left.isEmpty ? "" : left.removeFirst()
    }
}

/// A socket that hands each connection to `serve`: for what a real pledge cannot be made to do.
final class Listener: @unchecked Sendable {
    private let descriptor: Int32
    private let path: String

    init(path: String, serve: @escaping @Sendable (Int32) -> Void) throws {
        self.path = path
        _ = unlink(path)
        #if canImport(Darwin)
        let kind = SOCK_STREAM
        #else
        let kind = Int32(SOCK_STREAM.rawValue)
        #endif
        descriptor = socket(AF_UNIX, kind, 0)
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(path.utf8)
        guard bytes.count < MemoryLayout.size(ofValue: address.sun_path) else { throw CheckFailed("path too long: \(path)") }
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: bytes) }
        let bound = withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(descriptor, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard bound == 0, listen(descriptor, 16) == 0 else { throw CheckFailed("cannot listen: \(errno)") }
        let listening = descriptor
        let thread = Thread {
            while true {
                let connection = accept(listening, nil, nil)
                if connection < 0 { return }
                serve(connection)
            }
        }
        thread.start()
    }

    func stop() {
        _ = shutdown(descriptor, Int32(SHUT_RDWR))
        _ = close(descriptor)
        _ = unlink(path)
    }
}
