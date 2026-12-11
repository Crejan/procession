import Foundation

/// One sign, check or retire while it is pending: its deadline, and what ended it first. It knows no context and no
/// key: who shows a prompt waits here for the moment it must close it.
final class Call {
    private enum State {
        case open
        case closed(Closing)
        /// pledge has gone, or broke the protocol: no reply is written.
        case gone
        case over
    }

    private let condition = NSCondition()
    private let now: () -> UInt64
    private let deadline: UInt64
    private var state = State.open

    /// A call whose request was read now. `now` is the clock of its deadline, in nanoseconds: the system's, except
    /// where a test passes one it moves.
    init(timeout milliseconds: UInt32, now: @escaping () -> UInt64 = Call.system) {
        self.now = now
        deadline = now() + UInt64(milliseconds) * 1_000_000
    }

    /// Goes on while the Mac sleeps.
    static func system() -> UInt64 { clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW) }

    func stop() {
        condition.lock()
        if case .open = state {
            state = .closed(now() >= deadline ? .deadline : .stop)
        }
        condition.broadcast()
        condition.unlock()
    }

    func leave() {
        condition.lock()
        state = .gone
        condition.broadcast()
        condition.unlock()
    }

    /// Waits until the call is over or its prompt must be closed; true for the latter.
    func waitToClose() -> Bool {
        condition.lock()
        defer { condition.unlock() }
        while true {
            switch state {
            case .over: return false
            case .closed, .gone: return true
            case .open: break
            }
            let at = now()
            if at >= deadline {
                state = .closed(.deadline)
                return true
            }
            // In slices, because the condition's clock is not the deadline's.
            let left = min(Double(deadline - at) / 1e9, 0.25)
            _ = condition.wait(until: Date(timeIntervalSinceNow: left))
        }
    }

    /// Whether the call was closed before it was answered, and why. Asked before a prompt is shown.
    var closing: Closing? {
        condition.lock()
        defer { condition.unlock() }
        return outcome
    }

    /// Takes the call's answer as given: what closed it before that, if anything. Later stops and the deadline do
    /// nothing more.
    func answered() -> Closing? {
        condition.lock()
        defer { condition.unlock() }
        let closing = outcome
        state = .over
        condition.broadcast()
        return closing
    }

    private var outcome: Closing? {
        switch state {
        case .closed(let closing): return closing
        // Nothing is written then; the ending only has to be one that does nothing.
        case .gone: return .stop
        case .open: return now() >= deadline ? .deadline : nil
        case .over: return nil
        }
    }
}
