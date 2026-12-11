import Foundation

/// Answers at once, or, for the words "wait", when its call is closed.
final class Stub: Answering {
    let asks = true
    /// A call that waits has begun to: its deadline is set.
    let asked = DispatchSemaphore(value: 0)
    let closed = DispatchSemaphore(value: 0)
    /// The call that waits, or the last that did.
    private(set) var pending: Call?
    var listed: [ListedKey] = []

    func list() -> Reply { .list(listed) }
    func create(keyType: String, meta: Data, protection: Protection, purpose: Purpose) -> Reply { .error("stub") }
    func sign(blob: Data, data: Data, words: String, call: Call) -> Reply { answer(words, call, .done(Data([0xaa]))) }
    func check(words: String, call: Call) -> Reply { answer(words, call, .done(nil)) }
    func retire(blob: Data, words: String, call: Call) -> Reply { answer(words, call, .done(nil)) }

    private func answer(_ words: String, _ call: Call, _ done: Ending) -> Reply {
        if words == "wait" {
            pending = call
            asked.signal()
            if call.waitToClose() { closed.signal() }
        }
        return .ending(call.answered().map(Ending.closed) ?? done)
    }
}

/// A server in a thread, spoken to as pledge speaks to a holder.
private final class Rig {
    let holder = Stub()
    /// The clock of the holder's deadlines: it moves only where a test moves it.
    let hand = Hand()
    private let toHolder = Pipe()
    private let fromHolder = Pipe()
    private let ended = DispatchSemaphore(value: 0)
    private var status: Int32?
    private var inputOpen = true

    init(agree: Bool = true) {
        let server = Server(
            holder, input: toHolder.fileHandleForReading.fileDescriptor,
            output: fromHolder.fileHandleForWriting.fileDescriptor, now: hand.now)
        Thread {
            self.status = server.serve()
            try? self.fromHolder.fileHandleForWriting.close()
            self.ended.signal()
        }.start()
        if agree {
            send(.version(1))
            expectEqual(reply(), .version(asks: true), "the version")
        }
    }

    func send(_ request: Request) { send(HolderProtocol.frame(request.message)) }

    func send(_ bytes: Data) { toHolder.fileHandleForWriting.write(bytes) }

    /// The next reply; nil if the holder has ended its output, or none comes while the hang guard waits.
    func reply() -> Reply? {
        guard let header = read(4) else { return nil }
        let length = Int(header.reduce(0) { ($0 << 8) | UInt32($1) })
        return read(length).flatMap { Reply(message: $0) }
    }

    private func read(_ count: Int) -> Data? {
        var bytes = Data()
        let fd = fromHolder.fileHandleForReading.fileDescriptor
        while bytes.count < count {
            var ready = pollfd(fd: fd, events: Int16(POLLIN), revents: 0)
            guard poll(&ready, 1, Int32(hangGuard * 1000)) == 1 else { return nil }
            var part = [UInt8](repeating: 0, count: count - bytes.count)
            let n = Darwin.read(fd, &part, part.count)
            if n <= 0 { return nil }
            bytes.append(contentsOf: part.prefix(n))
        }
        return bytes
    }

    func hangUp() {
        if inputOpen { try? toHolder.fileHandleForWriting.close() }
        inputOpen = false
    }

    /// The status the holder ended with; nil if it still runs.
    func exit() -> Int32? {
        ended.wait(timeout: .now() + hangGuard) == .success ? status : nil
    }

    /// The holder must end with `wanted`, and everything it wrote was read before.
    func expectEnd(_ wanted: Int32, _ what: String, line: UInt = #line) {
        let found = exit()
        expect(found == wanted, "\(what): status \(String(describing: found)), wanted \(wanted)", line: line)
        expect(reply() == nil, "\(what): something was written", line: line)
    }
}

private func sign(_ words: String, timeout: UInt32 = millis(60_000)) -> Request {
    .sign(blob: Data([1]), data: Data([2]), words: words, timeout: timeout)
}

private let waiting: [(String, (UInt32) -> Request)] = [
    ("sign", { sign("wait", timeout: $0) }),
    ("check", { .check(words: "wait", timeout: $0) }),
    ("retire", { .retire(blob: Data([1]), words: "wait", timeout: $0) }),
]

private func isError(_ reply: Reply?) -> Bool {
    if case .error? = reply { return true }
    return false
}

func serverTests() {
    Harness.test("nothing_is_answered_before_the_version_is_agreed") {
        let rig = Rig(agree: false)
        let others = [Request.list, sign("w"), .check(words: "w", timeout: millis(1)), .retire(blob: Data(), words: "w", timeout: millis(1))]
        for request in others {
            rig.send(request)
            expect(isError(rig.reply()), "before any version: \(request)")
        }
        rig.send(.version(2))
        expectEqual(rig.reply(), .version(asks: true), "its own version is told all the same")
        rig.send(.list)
        expect(isError(rig.reply()), "after another version")
        rig.send(.version(1))
        expectEqual(rig.reply(), .version(asks: true))
        rig.send(.list)
        expectEqual(rig.reply(), .list([]))
        rig.hangUp()
    }

    Harness.test("a_request_that_does_not_read_gets_an_error_and_the_holder_goes_on") {
        let rig = Rig()
        for bytes in [[99], [2, 1], [1, 0], [7, 0]] as [[UInt8]] {
            rig.send(HolderProtocol.frame(Data(bytes)))
            expect(isError(rig.reply()), "\(bytes)")
        }
        rig.send(sign("w"))
        expectEqual(rig.reply(), .ending(.done(Data([0xaa]))))
        rig.hangUp()
    }

    Harness.test("a_broken_frame_ends_the_holder_and_nothing_is_written") {
        let long = Data(repeating: 99, count: HolderProtocol.maxMessage)
        for (what, bytes) in [
            ("length 0", Wire.u32(0)),
            ("a byte over the limit", Wire.u32(UInt32(HolderProtocol.maxMessage + 1)) + Data([99])),
            ("all ones", Data(repeating: 0xff, count: 8)),
        ] {
            let rig = Rig()
            rig.send(bytes)
            rig.expectEnd(1, what)
        }
        for (what, bytes) in [("a length cut short", Data([0, 0])), ("a message cut short", Data([0, 0, 0, 2, 1]))] {
            let rig = Rig()
            rig.send(bytes)
            rig.hangUp()
            rig.expectEnd(1, what)
        }
        let atTheLimit = Rig()
        atTheLimit.send(HolderProtocol.frame(long))
        expect(isError(atTheLimit.reply()), "a message at the limit is read")
        atTheLimit.hangUp()
        let asking = Rig()
        asking.send(sign("wait"))
        asking.send(Wire.u32(0))
        asking.expectEnd(1, "with a prompt open")
        expectSignal(asking.holder.closed, "the prompt is closed")
    }

    Harness.test("stop_ends_the_pending_call_and_has_no_reply_of_its_own") {
        for (what, request) in waiting {
            let rig = Rig()
            rig.send(.stop)
            rig.send(request(millis(60_000)))
            expectSignal(rig.holder.asked, "\(what) is asked")
            // Had the stop before it counted, the call would end as stopped, not at its deadline.
            rig.hand.advance(60_000)
            expectEqual(rig.reply(), .ending(.closed(.deadline)), "\(what): a stop before it counts for nothing")
            rig.send(request(millis(60_000)))
            expectSignal(rig.holder.asked, "\(what) is asked again")
            rig.send(.stop)
            expectEqual(rig.reply(), .ending(.closed(.stop)), what)
            // A late stop has no reply: what comes next is the list's, and nothing after it.
            rig.send(.stop)
            rig.send(.list)
            expectEqual(rig.reply(), .list([]), "the next request after a late stop")
            rig.hangUp()
            rig.expectEnd(0, "\(what): a stop was answered")
        }
    }

    Harness.test("any_message_but_stop_during_a_pending_call_ends_the_holder") {
        for (what, request) in waiting {
            for other in [Request.list.message, Request.version(1).message, request(1).message, Data([7, 0]), Data([99])] {
                let rig = Rig()
                rig.send(request(millis(60_000)))
                rig.send(HolderProtocol.frame(other))
                rig.expectEnd(1, "\(what), then \(Array(other.prefix(2)))")
                expectSignal(rig.holder.closed, "the prompt is closed")
            }
        }
    }

    Harness.test("the_holder_itself_ends_the_prompt_at_the_timeout") {
        for (what, request) in waiting {
            let rig = Rig()
            // A millisecond before the timeout a stop is still what ends the call; at the timeout it has ended.
            rig.send(request(millis(300)))
            expectSignal(rig.holder.asked, "\(what) is asked")
            rig.hand.advance(299)
            rig.send(.stop)
            expectEqual(rig.reply(), .ending(.closed(.stop)), "\(what): before its timeout")
            rig.send(request(millis(300)))
            expectSignal(rig.holder.asked, "\(what) is asked again")
            rig.hand.advance(300)
            expectEqual(rig.reply(), .ending(.closed(.deadline)), what)
            rig.send(.list)
            expectEqual(rig.reply(), .list([]), "and the holder goes on")
            rig.hangUp()
        }
    }

    Harness.test("a_stop_that_comes_after_the_deadline_is_the_deadline") {
        let hand = Hand()
        let call = Call(timeout: millis(1), now: hand.now)
        hand.advance(1)
        call.stop()
        expectEqual(call.answered(), .deadline)
    }

    Harness.test("when_pledge_has_gone_the_prompt_is_closed_and_nothing_is_written") {
        for (what, request) in waiting {
            let rig = Rig()
            rig.send(request(millis(60_000)))
            rig.hangUp()
            rig.expectEnd(0, what)
            expectSignal(rig.holder.closed, "the prompt is closed")
        }
        let idle = Rig()
        idle.hangUp()
        idle.expectEnd(0, "with nothing pending")
    }

    Harness.test("a_reply_longer_than_a_message_is_an_error_not_a_broken_frame") {
        let rig = Rig()
        let meta = Data(count: HolderProtocol.maxMessage)
        rig.holder.listed = [
            ListedKey(blob: Data(), meta: meta, protection: .none, purpose: .bound, ended: false)
        ]
        rig.send(.list)
        expect(isError(rig.reply()), "a list that is too long")
        rig.hangUp()
    }
}
