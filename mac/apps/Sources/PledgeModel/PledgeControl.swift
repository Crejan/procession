import Foundation
import SocketClient
#if canImport(Darwin)
import Darwin
#else
import Glibc
#endif

/// Why a command of `control.sock` gave nothing.
public enum PledgeError: Error, Equatable, Sendable {
    /// No `pledge serve` answers at the socket.
    case notRunning
    /// The connection ended with no answer: a release's pledge drops a program it does not admit and tells it nothing;
    /// a pledge that ends does the same.
    case dropped
    /// pledge said no, with this code.
    case refused(String)
    case timedOut
    /// What came back is not what this app speaks.
    case badAnswer(String)
    case transport(SocketFailure)

    init(_ failure: SocketFailure) {
        switch failure {
        case .nothingListens: self = .notRunning
        case .closed: self = .dropped
        case .timedOut: self = .timedOut
        default: self = .transport(failure)
        }
    }
}

/// Where `pledge serve` binds its sockets: the rule of `p-ledge`'s `paths.rs`, so that the app finds the pledge the
/// command line finds.
public enum PledgeSockets {
    public static func directory(environment: [String: String], user: UInt32) -> String {
        for name in ["XDG_RUNTIME_DIR", "TMPDIR"] {
            if let base = environment[name], !base.isEmpty {
                return (base.hasSuffix("/") ? base : base + "/") + "pledge"
            }
        }
        return "/tmp/pledge-\(user)"
    }

    /// `--socket-dir D` as the command line takes it, else the default.
    public static func controlSocket(arguments: [String], environment: [String: String]) -> String {
        var directory = directory(environment: environment, user: getuid())
        if let at = arguments.firstIndex(of: "--socket-dir"), at + 1 < arguments.count {
            directory = arguments[at + 1]
        }
        return directory + "/control.sock"
    }
}

/// pledge's end of `control.sock` as a client sees it. Each command has a connection of its own, so that one that waits
/// for the person holds up no other.
public struct PledgeControl: Sendable {
    /// The longest line, `p-ledge`'s `MAX_LINE`.
    public static let maxLine = 96 * 1024
    public static let schemaVersion: Int64 = 1
    /// For a command that asks nobody.
    public static let quick: TimeInterval = 30
    /// For a command that may wait for the person in pledge's dialog or at the key holder.
    public static let asksThePerson: TimeInterval = 180

    public let socketPath: String

    public init(socketPath: String) { self.socketPath = socketPath }

    public func call(
        _ name: String, _ args: [String: JSONValue] = [:], within seconds: TimeInterval = PledgeControl.quick
    ) throws -> JSONValue {
        do {
            let socket = try LineSocket.connecting(to: socketPath)
            return try Self.exchange(socket, name, args, within: seconds)
        } catch let failure as SocketFailure {
            throw PledgeError(failure)
        }
    }

    /// A connection on which every entry of the record comes as it is written.
    public func subscribe() throws -> PledgeEvents {
        do {
            let socket = try LineSocket.connecting(to: socketPath)
            let data = try Self.exchange(socket, "events.subscribe", [:], within: Self.quick)
            guard let seq = data["seq"].int else { throw PledgeError.badAnswer("events.subscribe without seq") }
            return PledgeEvents(socket: socket, seq: seq)
        } catch let failure as SocketFailure {
            throw PledgeError(failure)
        }
    }

    private static func exchange(
        _ socket: LineSocket, _ name: String, _ args: [String: JSONValue], within seconds: TimeInterval
    ) throws -> JSONValue {
        let command = JSONValue.object([
            "schema_version": .int(schemaVersion), "type": .string("command"), "ref": .string("1"),
            "name": .string(name), "args": .object(args),
        ])
        try socket.writeLine(command.encoded(), within: quick)
        guard let line = try socket.readLine(limit: maxLine, within: seconds) else { throw PledgeError.dropped }
        let reply = try message(line)
        if reply["type"].string == "error" {
            throw PledgeError.badAnswer(reply["error"].string ?? "error")
        }
        guard reply["type"].string == "reply", reply["ref"].string == "1" else {
            throw PledgeError.badAnswer("no reply to the command")
        }
        switch reply["result"].string {
        case "ok": return reply["data"]
        case "error": throw PledgeError.refused(reply["error"].string ?? "?")
        default: throw PledgeError.badAnswer("a reply with no result")
        }
    }

    static func message(_ line: Data) throws -> JSONValue {
        let value: JSONValue
        do {
            value = try JSONValue.parse(line)
        } catch {
            throw PledgeError.badAnswer("a line that is no JSON")
        }
        guard value["schema_version"].int == schemaVersion else {
            throw PledgeError.badAnswer("another schema_version")
        }
        return value
    }
}

/// One event of a subscription.
public enum PledgeEvent: Equatable, Sendable {
    /// An entry of the record.
    case entry(RecordEntry)
    /// A job changed.
    case job
    /// `status.vpn`, whole, because it changed (the renewal's state included, which no entry of the record carries).
    case vpn(JSONValue)
    /// pledge dropped this subscriber for not keeping up: subscribe again and read what is missing.
    case lost
    /// An event this app does not know.
    case unknown(String)

    static func of(_ message: JSONValue) throws -> PledgeEvent {
        guard message["type"].string == "event", let name = message["name"].string else {
            throw PledgeError.badAnswer("no event")
        }
        if !message["seq"].isNull {
            guard let entry = RecordEntry(message["data"]) else { throw PledgeError.badAnswer("an entry without seq") }
            return .entry(entry)
        }
        switch name {
        case "job": return .job
        case "vpn": return .vpn(message["data"])
        case "lost": return .lost
        default: return .unknown(name)
        }
    }
}

/// The reading end of a subscription. One thread reads; `cut` may come from another.
public final class PledgeEvents: @unchecked Sendable {
    private let socket: LineSocket
    /// The last entry written before the subscription: every later one comes as an event.
    public let seq: Int64

    init(socket: LineSocket, seq: Int64) {
        self.socket = socket
        self.seq = seq
    }

    /// Waits for the next event; `nil` when the connection ended.
    public func next() throws -> PledgeEvent? {
        do {
            guard let line = try socket.readLine(limit: PledgeControl.maxLine, within: nil) else { return nil }
            return try PledgeEvent.of(PledgeControl.message(line))
        } catch let failure as SocketFailure {
            throw PledgeError(failure)
        }
    }

    /// Whether another event is there already.
    public var hasMore: Bool { socket.hasMore }

    public func cut() { socket.cut() }
}
