// The dialog's end of the pipe: ../../doc/dialog-protocol.md, section 6. One question, one ending, then the process
// ends. It ends without running anything that was set up to run at an exit: the ending is on the pipe by then.

import Foundation

/// Lines of diagnosis, on standard error. Never the title, a label or a value.
enum DialogLog {
    static func line(_ text: String) {
        let bytes = Array("pledge-dialog: \(text)\n".utf8)
        _ = Darwin.write(STDERR_FILENO, bytes, bytes.count)
    }
}

final class DialogSession {
    private let input: Int32
    /// Where the messages go. Only this class writes there, but for the build without a window, which may write a
    /// message no dialog would.
    let output: Int32

    private let lock = NSLock()
    private var over = false
    private var saidShowing = false

    init(input: Int32, output: Int32) {
        self.input = input
        self.output = output
    }

    /// The one show: it reads, names this version and can be shown. For anything else nothing is written, the reason
    /// is on standard error, and nil comes back. From here on stop, the deadline and pledge's end are watched.
    func begin() -> DialogShow? {
        switch readMessage() {
        case .end:
            _exit(0)
        case .broken:
            DialogLog.line("a broken frame where the show was expected")
            return nil
        case .message(let message):
            if let asked = DialogRequest.versionAsked(message), asked != DialogProtocol.version {
                DialogLog.line("asked for version \(asked), this program speaks version \(DialogProtocol.version)")
                return nil
            }
            guard case .show(let show)? = DialogRequest(message: message) else {
                DialogLog.line("the first message is not a show that reads and can be shown: nothing is shown")
                return nil
            }
            watch(show.timeout)
            return show
        }
    }

    /// The window is up with every line. Said once, and not after the ending.
    func showing() {
        lock.lock()
        defer { lock.unlock() }
        guard !over, !saidShowing else { return }
        saidShowing = true
        _ = put(.showing(DialogProtocol.version))
    }

    /// The ending: written once, then the process ends. Whoever comes second waits for that.
    func end(_ answer: DialogAnswer) -> Never {
        lock.lock()
        if over {
            lock.unlock()
            DialogSession.park()
        }
        over = true
        _ = put(answer)
        _exit(0)
    }

    /// pledge has gone or broke the protocol, or nothing can be shown: nothing more is written.
    func leave(_ status: Int32) -> Never {
        lock.lock()
        if over {
            lock.unlock()
            DialogSession.park()
        }
        over = true
        _exit(status)
    }

    /// Waits for the end of the process.
    static func park() -> Never {
        while true { sleep(1000) }
    }

    /// Goes on while the Mac sleeps.
    private static func now() -> UInt64 { clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW) }

    private func watch(_ timeout: UInt32) {
        let deadline = DialogSession.now() + UInt64(timeout) * 1_000_000
        Thread {
            while true {
                let now = DialogSession.now()
                if now >= deadline { self.end(.closed(.deadline)) }
                // In slices: a sleep is not on the deadline's clock.
                Thread.sleep(forTimeInterval: min(Double(deadline - now) / 1e9, 0.25))
            }
        }.start()
        Thread {
            switch self.readMessage() {
            case .message(let message):
                guard DialogRequest(message: message) == .stop else {
                    DialogLog.line("a message other than stop")
                    self.leave(1)
                }
                self.end(.closed(.stop))
            case .end:
                self.leave(0)
            case .broken:
                DialogLog.line("a broken frame")
                self.leave(1)
            }
        }.start()
    }

    private func put(_ answer: DialogAnswer) -> Bool {
        let frame = DialogProtocol.frame(answer.message)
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
        guard header.count == 4, (1...DialogProtocol.maxFromPledge).contains(length), let message = read(length),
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
            if n < 0 { return nil }
            if n == 0 { break }
            filled += n
        }
        return bytes.prefix(filled)
    }
}
