// The holder's end of the connection: ../../doc/holder-protocol.md, sections 7 and 8.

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

final class Server {
    private let holder: Answering
    private let input: Int32
    private let output: Int32
    private var agreed = false

    // What follows is shared with the thread of the pending call.
    private let condition = NSCondition()
    private var pending: Call?
    private var leaving = false

    init(_ holder: Answering, input: Int32, output: Int32) {
        self.holder = holder
        self.input = input
        self.output = output
    }

    /// Serves until pledge ends the connection (status 0) or breaks the protocol (status 1).
    func serve() -> Int32 {
        while true {
            switch readMessage() {
            case .message(let message):
                if !take(message) { return leave(1) }
            case .end:
                return leave(0)
            case .broken:
                return leave(1)
            }
        }
    }

    /// False if the message ends the holder.
    private func take(_ message: Data) -> Bool {
        let request = Request(message: message)
        condition.lock()
        if let pending {
            condition.unlock()
            guard request == .stop else { return false }
            pending.stop()
            return true
        }
        let gone = leaving
        condition.unlock()
        if gone { return false }
        if request == .stop { return true }
        guard let request else { return write(.error("the request does not read")) }
        if case .version(let version) = request {
            agreed = version == HolderProtocol.version
            return write(.version(asks: holder.asks))
        }
        guard agreed else { return write(.error("version first")) }
        switch request {
        case .version, .stop:
            return true
        case .list:
            return write(autoreleasepool { holder.list() })
        case .create(let keyType, let meta, let protection, let purpose):
            return write(
                autoreleasepool {
                    holder.create(keyType: keyType, meta: meta, protection: protection, purpose: purpose)
                })
        case .sign(let blob, let data, let words, let timeout):
            start(timeout) { [holder] call in holder.sign(blob: blob, data: data, words: words, call: call) }
        case .check(let words, let timeout):
            start(timeout) { [holder] call in holder.check(words: words, call: call) }
        case .retire(let blob, let words, let timeout):
            start(timeout) { [holder] call in holder.retire(blob: blob, words: words, call: call) }
        }
        return true
    }

    /// Runs a call that may ask beside the reading of the input.
    private func start(_ timeout: UInt32, _ body: @escaping (Call) -> Reply) {
        let call = Call(timeout: timeout)
        condition.lock()
        pending = call
        condition.unlock()
        Thread {
            let reply = autoreleasepool { body(call) }
            // Cleared and answered in one step: pledge's next request finds nothing pending.
            self.condition.lock()
            self.pending = nil
            if !self.leaving, !self.put(reply) { self.leaving = true }
            self.condition.broadcast()
            self.condition.unlock()
        }.start()
    }

    /// Ends the pending prompt, if there is one, and writes nothing more.
    private func leave(_ status: Int32) -> Int32 {
        condition.lock()
        defer { condition.unlock() }
        leaving = true
        pending?.leave()
        let patience = Date(timeIntervalSinceNow: 2)
        while pending != nil, condition.wait(until: patience) {}
        return status
    }

    private func write(_ reply: Reply) -> Bool {
        condition.lock()
        defer { condition.unlock() }
        return put(reply)
    }

    private func put(_ reply: Reply) -> Bool {
        var message = reply.message
        if message.count > HolderProtocol.maxMessage {
            message = Reply.error("the reply is longer than a message may be").message
        }
        let frame = HolderProtocol.frame(message)
        return frame.withUnsafeBytes { bytes in
            var written = 0
            while written < bytes.count {
                let n = Darwin.write(output, bytes.baseAddress! + written, bytes.count - written)
                if n < 0, errno == EINTR { continue }
                if n <= 0 { return false }
                written += n
            }
            return true
        }
    }

    private enum Input {
        case message(Data)
        case end
        case broken
    }

    private func readMessage() -> Input {
        guard let header = read(4) else { return .broken }
        if header.isEmpty { return .end }
        let length = Int(header.reduce(0) { ($0 << 8) | UInt32($1) })
        guard header.count == 4, (1...HolderProtocol.maxMessage).contains(length), let message = read(length),
            message.count == length
        else { return .broken }
        return .message(message)
    }

    /// `count` bytes, fewer if the input ends before; nil if reading fails.
    private func read(_ count: Int) -> Data? {
        var bytes = Data(count: count)
        var filled = 0
        while filled < count {
            let n = bytes.withUnsafeMutableBytes {
                Darwin.read(input, $0.baseAddress! + filled, count - filled)
            }
            if n < 0, errno == EINTR { continue }
            // A pledge that went with a reply unread leaves a reset: its end, as end of file is.
            if n == 0 || (n < 0 && errno == ECONNRESET) { break }
            if n < 0 { return nil }
            filled += n
        }
        return bytes.prefix(filled)
    }
}
