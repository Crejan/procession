import Foundation
import PreserveModel
import SocketClient
#if canImport(Darwin)
import Darwin
#else
import Glibc
#endif

/// The window of preserve's app is drawn from `PreserveState`, and its notice bar says what `link` says. These checks
/// give the session the peers a Mac can have (none, one that accepts and says nothing, one that greets and never
/// answers `status`) and ask what the window would be built from: the same panes in its side bar before the first
/// state and after each. What it draws from that is the Mac's to show.
func windowChecks(scratch: String) {
    Harness.check("the_window_draws_its_panes_whatever_the_peers_answer") {
        let path = scratch + "/w.sock"
        let seen = PreserveSeen()
        let session = PreserveSession(socketPath: path, retry: 0.1, answerWithin: 0.5) { seen.put($0) }
        session.start()
        defer { session.stop() }
        let panes = PreservePanes.listed(for: PreserveState())
        expectEqual(panes.map { $0.id }, ["backup", "sources", "snapshots", "jobs", "repository", "setup"], "the panes at the start")
        // No preserve: the link says so.
        let none = try seen.wait("preserve is not running") { $0.link == .down(.notRunning) }
        expectEqual(PreservePanes.listed(for: none), panes, "the panes where preserve is not running")

        // A preserve that accepts and says nothing, not even its greeting.
        let silent = try Listener(path: path) { connection in
            readUntilClosed(connection)
        }
        _ = try seen.wait("no greeting in time") { $0.link == .down(.timedOut) }
        silent.stop()
        _ = try seen.wait("preserve is not running again") { $0.link == .down(.notRunning) }

        // A preserve that greets, takes the subscription and never answers `status`.
        let mute = try Listener(path: path) { connection in
            for answer in [#"{"schema_version":1,"type":"hello","can":["jobs"]}"#, nil] {
                guard let line = readLine(connection) else { break }
                let id = (try? JSONValue.parse(line))?["id"].string ?? "1"
                let text = answer ?? #"{"schema_version":1,"type":"answer","id":"\#(id)","result":{"subscription":"s1","seq":0}}"#
                guard send(connection, text) else { break }
            }
            _ = readLine(connection)
            readUntilClosed(connection)
        }
        defer { mute.stop() }
        let late = try seen.wait("no status in time") { $0.link == .down(.timedOut) && $0.status == nil }
        expectEqual(late.link, .down(.timedOut), "the cause is in the state the window is built from")
        expectEqual(PreservePanes.listed(for: late), panes, "the panes where preserve does not answer")
    }
}

private func send(_ connection: Int32, _ text: String) -> Bool {
    let line = text + "\n"
    #if canImport(Darwin)
    return line.withCString { send(connection, $0, strlen($0), 0) } > 0
    #else
    return line.withCString { send(connection, $0, strlen($0), Int32(MSG_NOSIGNAL)) } > 0
    #endif
}

/// One line of what the client wrote, `nil` where it closed.
private func readLine(_ connection: Int32) -> Data? {
    var line = Data()
    var byte: UInt8 = 0
    while recv(connection, &byte, 1, 0) == 1 {
        if byte == 0x0A { return line }
        line.append(byte)
    }
    return nil
}

private func readUntilClosed(_ connection: Int32) {
    var chunk = [UInt8](repeating: 0, count: 4096)
    while recv(connection, &chunk, chunk.count, 0) > 0 {}
    _ = close(connection)
}
