// The fake holder's end of the one connection of its socket: ../../../doc/holder-protocol.md, sections 2, 7 and 8.

import Foundation

final class Server {
    private let desk: Desk
    private let line: Line
    private let input: Int32

    init(_ holder: Answering, input: Int32, output: Int32, now: @escaping () -> UInt64 = Call.system) {
        desk = Desk(holder, now: now)
        self.input = input
        line = Line { frame in Server.write(frame, to: output) }
    }

    /// Serves until pledge ends the connection (status 0) or breaks the protocol (status 1).
    func serve() -> Int32 {
        while true {
            switch readMessage() {
            case .message(let message):
                if !desk.take(message, line) { return leave(1) }
            case .end:
                return leave(0)
            case .broken:
                return leave(1)
            }
        }
    }

    /// Ends the pending prompt, if there is one, and writes nothing more.
    private func leave(_ status: Int32) -> Int32 {
        desk.end(line)
        return status
    }

    private static func write(_ frame: Data, to output: Int32) -> Bool {
        frame.withUnsafeBytes { bytes in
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
