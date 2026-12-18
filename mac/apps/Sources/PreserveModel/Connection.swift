import Foundation
import SocketClient

/// Why preserve's socket gave nothing.
public enum PreserveError: Error, Equatable, Sendable {
    /// No `preserve serve` answers at the socket.
    case notRunning
    /// The connection ended with no answer.
    case dropped
    case timedOut
    /// preserve's `error` in place of an answer: its code, its fixed word for the reason, and the job that holds a
    /// repository where the code is `busy`.
    case refused(code: String, reason: String?, job: String?)
    /// A refusal of a change of what is backed up that says where: the number of the line of the excludes that is
    /// refused, or the member that is out of bounds.
    case refusedAt(code: String, reason: String?, line: Int64?, member: String?)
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

/// Where a person's `preserve serve` binds its socket on a Mac (`doc/socket-protocol.md`, "Transport").
public enum PreserveSockets {
    /// `--socket-dir D` as the daemon takes it, else the place in the person's home.
    public static func socket(arguments: [String], environment: [String: String]) -> String {
        var directory = (environment["HOME"] ?? NSHomeDirectory()) + "/Library/Application Support/p-reserve"
        if let at = arguments.firstIndex(of: "--socket-dir"), at + 1 < arguments.count {
            directory = arguments[at + 1]
        }
        return directory + "/p-reserve.sock"
    }
}

/// One connection to preserve's socket (`doc/socket-protocol.md`): greeted at its start, then requests, each answered
/// once under its identifier, and between them the events of its subscriptions. One thread reads it and calls back, so
/// that answers and events arrive in the order preserve wrote them.
final class PreserveConnection: @unchecked Sendable {
    typealias Reply = @Sendable (Result<JSONValue, PreserveError>) -> Void

    static let schemaVersion: Int64 = 1
    /// The longest answer or event.
    static let maxLine = 1024 * 1024
    static let quick: TimeInterval = 30

    let can: [String]
    private let socket: LineSocket
    private let lock = NSLock()
    private let writing = NSLock()
    private var pending: [String: Reply] = [:]
    private var count = 0
    private var ended: PreserveError?

    /// `within` is how long the greeting may take to be answered.
    init(socketPath: String, within: TimeInterval = PreserveConnection.quick) throws {
        do {
            socket = try LineSocket.connecting(to: socketPath)
            let hello = JSONValue.object([
                "schema_version": .int(Self.schemaVersion), "type": .string("hello"), "client": .string("preserve-app"),
            ])
            try socket.writeLine(hello.encoded(), within: within)
            guard let line = try socket.readLine(limit: Self.maxLine, within: within) else {
                throw PreserveError.dropped
            }
            let answer = try Self.message(line)
            if answer["type"].string == "error" { throw Self.refusal(answer) }
            guard answer["type"].string == "hello", let can = answer["can"].array else {
                throw PreserveError.badAnswer("no hello")
            }
            self.can = can.compactMap { $0.string }
        } catch let failure as SocketFailure {
            throw PreserveError(failure)
        }
    }

    /// Starts reading. `ended` comes once, after every request still open has been told.
    func listen(
        event: @escaping @Sendable (JSONValue) -> Void, ended: @escaping @Sendable (PreserveError) -> Void
    ) {
        let thread = Thread { [self] in
            let why = read(event)
            let open: [Reply] = locked {
                self.ended = why
                defer { pending = [:] }
                return Array(pending.values)
            }
            for reply in open { reply(.failure(why)) }
            ended(why)
        }
        thread.name = "preserve connection"
        thread.start()
    }

    private func read(_ event: @Sendable (JSONValue) -> Void) -> PreserveError {
        do {
            while let line = try socket.readLine(limit: Self.maxLine, within: nil) {
                let message = try Self.message(line)
                let type = message["type"].string
                if type == "event" {
                    event(message)
                    continue
                }
                guard type == "answer" || type == "error" else { continue }
                guard let id = message["id"].string, let reply = locked({ pending.removeValue(forKey: id) }) else {
                    // An error that names no request is about the connection.
                    if type == "error" { return Self.refusal(message) }
                    continue
                }
                reply(type == "answer" ? .success(message["result"]) : .failure(Self.refusal(message)))
            }
            return .dropped
        } catch let failure as SocketFailure {
            return PreserveError(failure)
        } catch let error as PreserveError {
            return error
        } catch {
            return .badAnswer("\(error)")
        }
    }

    /// Sends a request. `reply` is called once, on the reading thread (or here, where nothing could be sent).
    func send(_ type: String, _ args: [String: JSONValue] = [:], reply: @escaping Reply) {
        var message = args
        message["schema_version"] = .int(Self.schemaVersion)
        message["type"] = .string(type)
        let entered: (String?, PreserveError?) = locked {
            if let ended { return (nil, ended) }
            count += 1
            let id = String(count)
            pending[id] = reply
            return (id, nil)
        }
        guard let id = entered.0 else { return reply(.failure(entered.1 ?? .dropped)) }
        message["id"] = .string(id)
        do {
            let line = try JSONValue.object(message).encoded()
            writing.lock()
            defer { writing.unlock() }
            try socket.writeLine(line, within: Self.quick)
        } catch {
            // Half a line may be on the way: the connection is of no more use.
            socket.cut()
            if let waiting = locked({ pending.removeValue(forKey: id) }) {
                waiting(.failure((error as? SocketFailure).map(PreserveError.init) ?? .dropped))
            }
        }
    }

    /// Sends a request and waits for its answer. Never from a callback of this connection.
    func ask(_ type: String, _ args: [String: JSONValue] = [:], within seconds: TimeInterval) throws -> JSONValue {
        let answer = Answer()
        send(type, args) { answer.put($0) }
        return try answer.take(within: seconds)
    }

    func close() { socket.cut() }

    var isOpen: Bool { locked { ended == nil } }

    private static func message(_ line: Data) throws -> JSONValue {
        let value: JSONValue
        do {
            value = try JSONValue.parse(line)
        } catch {
            throw PreserveError.badAnswer("a line that is no JSON")
        }
        guard value["schema_version"].int == schemaVersion else {
            throw PreserveError.badAnswer("another schema_version")
        }
        return value
    }

    private static func refusal(_ message: JSONValue) -> PreserveError {
        if message["line"].int != nil || message["member"].string != nil {
            return .refusedAt(
                code: message["code"].string ?? "?", reason: message["reason"].string, line: message["line"].int,
                member: message["member"].string)
        }
        return .refused(code: message["code"].string ?? "?", reason: message["reason"].string, job: message["job"].string)
    }

    private func locked<T>(_ body: () -> T) -> T {
        lock.lock()
        defer { lock.unlock() }
        return body()
    }
}

private final class Answer: @unchecked Sendable {
    private let done = DispatchSemaphore(value: 0)
    private var result: Result<JSONValue, PreserveError>?

    func put(_ result: Result<JSONValue, PreserveError>) {
        self.result = result
        done.signal()
    }

    func take(within seconds: TimeInterval) throws -> JSONValue {
        guard done.wait(timeout: .now() + seconds) == .success, let result else { throw PreserveError.timedOut }
        return try result.get()
    }
}
