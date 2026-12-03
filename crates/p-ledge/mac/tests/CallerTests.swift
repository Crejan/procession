import Foundation

/// A listening Unix socket at a path of its own, and connections to it.
private final class Listening {
    let listener = socket(AF_UNIX, SOCK_STREAM, 0)
    private let path = "/tmp/pledge-tests.\(getpid()).\(UInt32.random(in: 0...UInt32.max))"

    init() {
        expect(withAddress { bind(listener, $0, $1) } == 0 && listen(listener, 2) == 0, "listening: errno \(errno)")
    }

    deinit { unlink(path) }

    private func withAddress<T>(_ body: (UnsafePointer<sockaddr>, socklen_t) -> T) -> T {
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: path.utf8) }
        let length = socklen_t(MemoryLayout<sockaddr_un>.size)
        return withUnsafePointer(to: &address) { $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { body($0, length) } }
    }

    /// A new connection; nil if none can be made.
    func connection() -> Int32? {
        let descriptor = socket(AF_UNIX, SOCK_STREAM, 0)
        if withAddress({ connect(descriptor, $0, $1) }) == 0 { return descriptor }
        close(descriptor)
        return nil
    }
}

/// The bytes that can be read within five seconds, up to `count`; empty at the end or a reset.
private func read(_ descriptor: Int32, _ count: Int) -> Data? {
    var ready = pollfd(fd: descriptor, events: Int16(POLLIN), revents: 0)
    guard poll(&ready, 1, 5000) == 1 else { return nil }
    var bytes = [UInt8](repeating: 0, count: count)
    let n = Darwin.read(descriptor, &bytes, count)
    return Data(bytes.prefix(max(n, 0)))
}

private func send(_ descriptor: Int32, _ request: Request) {
    let frame = HolderProtocol.frame(request.message)
    let written = frame.withUnsafeBytes { Darwin.write(descriptor, $0.baseAddress!, $0.count) }
    expectEqual(written, frame.count, "written")
}

private final class Outcome: @unchecked Sendable {
    var status: Int32?
}

private final class Silent: Answering {
    let asks = true
    func list() -> Reply { .list([]) }
    func create(keyType: String, meta: Data, protection: Protection, purpose: Purpose) -> Reply { .error("stub") }
    func sign(blob: Data, data: Data, words: String, call: Call) -> Reply { .error("stub") }
    func check(words: String, call: Call) -> Reply { .error("stub") }
    func retire(blob: Data, words: String, call: Call) -> Reply { .error("stub") }
}

func callerTests() {
    Harness.test("a_caller_is_answered_only_if_it_is_pledge_as_the_decision_names_it") {
        let good = CallerFacts(effectiveUser: 501, realUser: 501, validity: 0, status: 0x1_0001, entitlements: [])
        expect(Caller.refusal(good, effectiveUser: 501, realUser: 501) == nil, "pledge as it should be")
        var spoil: [(String, (inout CallerFacts) -> Void)] = [
            ("another effective user", { $0.effectiveUser = 0 }),
            ("another real user", { $0.realUser = 502 }),
            ("a requirement it does not satisfy", { $0.validity = -67050 }),
            ("no longer valid", { $0.status = 0x1_0000 }),
            ("ad hoc", { $0.status |= 0x2 }),
            ("no hardened runtime", { $0.status = 0x1 }),
            ("a debugger", { $0.status |= 0x1000_0000 }),
            ("entitlements that do not read", { $0.entitlements = nil }),
        ]
        for name in [
            "com.apple.security.get-task-allow", "com.apple.security.cs.disable-library-validation",
            "com.apple.security.cs.allow-dyld-environment-variables",
        ] {
            spoil.append((name, { $0.entitlements = [name] }))
        }
        for (what, change) in spoil {
            var facts = good
            change(&facts)
            expect(Caller.refusal(facts, effectiveUser: 501, realUser: 501) != nil, what)
        }
        expectEqual(
            Caller.requirement(team: "ABCDE12345", identifier: "de.example.pledge"),
            "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
                + " and certificate leaf[subject.OU] = \"ABCDE12345\" and identifier \"de.example.pledge\"")
        for identifier in ["", "a\" or anchor apple", "a b", "a\\", "pl\u{e9}dge"] {
            expect(!Caller.isIdentifier(identifier), "an identifier \(identifier)")
        }
        expect(Caller.isIdentifier("de.Example.pledge-try2"), "an identifier")
    }

    Harness.test("a_caller_that_does_not_pass_gets_not_a_byte") {
        let socket = Listening()
        guard let peer = socket.connection() else { return expect(false, "no connection") }
        defer { close(peer) }
        send(peer, .version(1))
        let caller = FakeCaller(refusing: "the test says so")
        expect(Entry.accept(socket.listener, caller) == nil, "it was let in")
        expectEqual(caller.asked, 1)
        expectEqual(read(peer, 16), Data(), "what it was sent")
    }

    Harness.test("one_connection_is_accepted_and_never_a_second") {
        let socket = Listening()
        guard let peer = socket.connection(), let waiting = socket.connection() else { return expect(false, "no connection") }
        defer {
            close(peer)
            close(waiting)
        }
        guard let accepted = Entry.accept(socket.listener, FakeCaller()) else { return expect(false, "not accepted") }
        defer { close(accepted) }
        expect(socket.connection() == nil, "a connection was still taken")
        expectEqual(read(waiting, 16), Data(), "one that waited is ended")
    }

    Harness.test("what_is_no_listening_unix_socket_is_not_accepted_on") {
        var ends: [Int32] = [0, 0]
        expectEqual(socketpair(AF_UNIX, SOCK_STREAM, 0, &ends), 0)
        var pipeEnds: [Int32] = [0, 0]
        expectEqual(pipe(&pipeEnds), 0)
        for descriptor in [ends[0], pipeEnds[0]] {
            let caller = FakeCaller()
            expect(Entry.accept(descriptor, caller) == nil, "accepted on \(descriptor)")
            expectEqual(caller.asked, 0)
        }
        for descriptor in ends + pipeEnds { close(descriptor) }
    }

    Harness.test("a_pledge_that_goes_with_a_reply_unread_is_the_end_not_a_broken_frame") {
        var ends: [Int32] = [0, 0]
        expectEqual(socketpair(AF_UNIX, SOCK_STREAM, 0, &ends), 0)
        let ended = DispatchSemaphore(value: 0)
        let outcome = Outcome()
        let server = Server(Silent(), input: ends[0], output: ends[0])
        Thread {
            outcome.status = server.serve()
            ended.signal()
        }.start()
        send(ends[1], .version(1))
        var ready = pollfd(fd: ends[1], events: Int16(POLLIN), revents: 0)
        expectEqual(poll(&ready, 1, 5000), 1, "a reply")
        close(ends[1])
        expect(ended.wait(timeout: .now() + 5) == .success, "the holder still serves")
        expectEqual(outcome.status, 0)
        close(ends[0])
    }
}
