// What the holder does with the messages of its connections: ../../doc/holder-protocol.md, sections 7 and 8, and the
// ADR mac-holder-binds-each-request-to-pledge, "The holder as a launchd service". One call is pending at a time in the
// process, whichever connection it came on. How a connection carries frames is not known here: fake/Server.swift has
// the socket, Service.swift the service.

import Foundation

/// What answers the requests. Each returns once, when the request is done with.
protocol Answering: AnyObject {
    var asks: Bool { get }
    func list() -> Reply
    func create(keyType: String, meta: Data, protection: Protection, purpose: Purpose) -> Reply
    func sign(blob: Data, data: Data, words: String, call: Call) -> Reply
    func check(words: String, call: Call) -> Reply
    func retire(blob: Data, words: String, call: Call) -> Reply
}

/// One connection, as the desk knows it.
final class Line {
    /// Writes one frame; false if the connection takes none any more.
    fileprivate let write: (Data) -> Bool
    fileprivate var agreed = false
    /// Nothing more is taken from it or written to it. Under the desk's lock.
    fileprivate var gone = false

    init(_ write: @escaping (Data) -> Bool) { self.write = write }
}

final class Desk {
    private final class Pending {
        let line: Line
        let call: Call

        init(_ line: Line, _ call: Call) {
            self.line = line
            self.call = call
        }
    }

    private let holder: Answering
    private let now: () -> UInt64
    // What follows is shared with the thread of the pending call.
    private let condition = NSCondition()
    private var pending: Pending?

    /// `now` is the clock of a call's deadline, as `Call.init` has it.
    init(_ holder: Answering, now: @escaping () -> UInt64 = Call.system) {
        self.holder = holder
        self.now = now
    }

    /// Takes one message that came on `line`, without its length. False: the message ends that connection.
    func take(_ message: Data, _ line: Line) -> Bool {
        let request = Request(message: message)
        condition.lock()
        if line.gone {
            condition.unlock()
            return false
        }
        if let pending {
            condition.unlock()
            // While a call is pending, nothing but the stop of its own connection is taken.
            guard pending.line === line, request == .stop else { return false }
            pending.call.stop()
            return true
        }
        condition.unlock()
        if request == .stop { return true }
        guard let request else { return write(.error("the request does not read"), line) }
        if case .version(let version) = request {
            line.agreed = version == HolderProtocol.version
            return write(.version(asks: holder.asks), line)
        }
        guard line.agreed else { return write(.error("version first"), line) }
        switch request {
        case .version, .stop:
            return true
        case .list:
            return write(autoreleasepool { holder.list() }, line)
        case .create(let keyType, let meta, let protection, let purpose):
            return write(
                autoreleasepool {
                    holder.create(keyType: keyType, meta: meta, protection: protection, purpose: purpose)
                }, line)
        case .sign(let blob, let data, let words, let timeout):
            start(line, timeout) { [holder] call in holder.sign(blob: blob, data: data, words: words, call: call) }
        case .check(let words, let timeout):
            start(line, timeout) { [holder] call in holder.check(words: words, call: call) }
        case .retire(let blob, let words, let timeout):
            start(line, timeout) { [holder] call in holder.retire(blob: blob, words: words, call: call) }
        }
        return true
    }

    /// `line` has ended, or is ended now: nothing more is written to it, and a prompt of its pending call closes.
    func end(_ line: Line) {
        condition.lock()
        defer { condition.unlock() }
        line.gone = true
        guard let ended = pending, ended.line === line else { return }
        ended.call.leave()
        let patience = Date(timeIntervalSinceNow: 2)
        while pending === ended, condition.wait(until: patience) {}
    }

    /// Runs a call that may ask beside the reading of the connections.
    private func start(_ line: Line, _ timeout: UInt32, _ body: @escaping (Call) -> Reply) {
        let call = Call(timeout: timeout, now: now)
        condition.lock()
        pending = Pending(line, call)
        condition.unlock()
        Thread {
            let reply = autoreleasepool { body(call) }
            // Cleared and answered in one step: the next request finds nothing pending.
            self.condition.lock()
            self.pending = nil
            if !line.gone, !self.put(reply, line) { line.gone = true }
            self.condition.broadcast()
            self.condition.unlock()
        }.start()
    }

    private func write(_ reply: Reply, _ line: Line) -> Bool {
        condition.lock()
        defer { condition.unlock() }
        return put(reply, line)
    }

    private func put(_ reply: Reply, _ line: Line) -> Bool {
        var message = reply.message
        if message.count > HolderProtocol.maxMessage {
            message = Reply.error("the reply is longer than a message may be").message
        }
        return line.write(HolderProtocol.frame(message))
    }
}
